//! The video decoder: turns compressed macroblocks into pixels.
//!
//! Halfwords go in, and as soon as a macroblock is complete, its pixels wait to be fetched.
//! Until then the input stands still, as if there was one output buffer.

use nostyra_core_kit::state_fields;

use crate::console::Console;
use crate::dma::{channel, NEVER};

/// Halfwords that fit into the input queue, and how full it may be to ask for more.
const INPUT: usize = 0x200;
const ENOUGH: u32 = 0x40;
/// Words of the largest macroblock: 16 by 16 pixels of 24 bits.
const OUTPUT: usize = 192;
/// Processor cycles that a block of 8 by 8 pixels takes.
const BLOCK_TIME: u64 = 512;

/// End of a block, and filling between blocks.
const END: u16 = 0xFE00;

/// From the order in the stream to the place in the block.
const PLACES: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

mod depth {
    pub const BITS_4: u32 = 0;
    pub const BITS_8: u32 = 1;
    pub const BITS_24: u32 = 2;
}

/// Blocks of a macroblock in the order of the stream.
const RED: u8 = 0;
const BLUE: u8 = 1;
const FIRST_LIGHT: u8 = 2;
const LAST_LIGHT: u8 = 5;

pub struct Mdec {
    /// The last command.
    command: u32,
    /// Halfwords that it still needs.
    remaining: u32,
    wants_input: bool,
    wants_output: bool,

    input: [u16; INPUT],
    input_start: u32,
    input_count: u32,

    /// For light, then for color.
    quantizers: [[u8; 64]; 2],
    scale: [i16; 64],

    /// The block that comes in: its number, the next place, and its own scale.
    block: u8,
    is_open: bool,
    place: u8,
    factor: u8,
    values: [i16; 64],
    colors: [[i8; 64]; 2],

    output: [u32; OUTPUT],
    /// Words that are there, and that were fetched.
    output_count: u32,
    output_at: u32,
    /// When the pixels can be fetched.
    output_ready: u64,
    /// When the DMA channels have to be looked at.
    due: u64,
}
state_fields!(Mdec:
    command, remaining, wants_input, wants_output, input, input_start, input_count, quantizers,
    scale, block, is_open, place, factor, values, colors, output, output_count, output_at,
    output_ready, due,
);

impl Mdec {
    pub fn new() -> Self {
        Self {
            command: 0,
            remaining: 0,
            wants_input: false,
            wants_output: false,
            input: [0; INPUT],
            input_start: 0,
            input_count: 0,
            quantizers: [[0; 64]; 2],
            scale: [0; 64],
            block: FIRST_LIGHT,
            is_open: false,
            place: 0,
            factor: 0,
            values: [0; 64],
            colors: [[0; 64]; 2],
            output: [0; OUTPUT],
            output_count: 0,
            output_at: 0,
            output_ready: 0,
            due: NEVER,
        }
    }

    pub fn next(&self) -> u64 {
        self.due
    }

    fn depth(&self) -> u32 {
        self.command >> 27 & 3
    }

    fn is_colored(&self) -> bool {
        self.depth() >= depth::BITS_24
    }

    /// Words of one macroblock.
    fn output_size(&self) -> u32 {
        match self.depth() {
            depth::BITS_4 => 8,
            depth::BITS_8 => 16,
            depth::BITS_24 => 192,
            _ => 128,
        }
    }

    fn has_output(&self, now: u64) -> bool {
        self.output_at < self.output_count && self.output_ready <= now
    }

    pub fn is_ready_for_input(&self) -> bool {
        self.wants_input && self.remaining > 0 && self.input_count < ENOUGH
    }

    pub fn is_ready_for_output(&self, now: u64) -> bool {
        self.wants_output && self.has_output(now)
    }

    pub fn status(&self, now: u64) -> u32 {
        let flag = |is_set: bool, bit: u32| u32::from(is_set) << bit;
        let has_output = self.has_output(now);
        let words = (self.remaining + self.input_count).div_ceil(2);
        let block = match self.block {
            _ if !self.is_colored() => 4,
            RED => 4,
            BLUE => 5,
            light => u32::from(light - FIRST_LIGHT),
        };
        words.wrapping_sub(1) & 0xFFFF
            | block << 16
            | (self.command >> 25 & 15) << 23
            | flag(self.is_ready_for_output(now), 27)
            | flag(self.is_ready_for_input(), 28)
            | flag(self.remaining > 0 || self.output_at < self.output_count, 29)
            | flag(self.input_count >= ENOUGH, 30)
            | flag(!has_output, 31)
    }

    fn write_control(&mut self, value: u32) {
        if value & 1 << 31 != 0 {
            *self = Self {
                quantizers: self.quantizers,
                scale: self.scale,
                ..Self::new()
            };
        }
        self.wants_input = value & 1 << 30 != 0;
        self.wants_output = value & 1 << 29 != 0;
    }

    pub fn write(&mut self, word: u32, now: u64) {
        if self.remaining == 0 && self.input_count == 0 && self.output_at >= self.output_count {
            self.start_command(word);
            return;
        }
        for half in [word as u16, (word >> 16) as u16] {
            if (self.input_count as usize) < INPUT {
                let at = (self.input_start + self.input_count) as usize % INPUT;
                self.input[at] = half;
                self.input_count += 1;
            }
        }
        self.run(now);
    }

    fn start_command(&mut self, word: u32) {
        self.command = word;
        self.block = if self.is_colored() { RED } else { FIRST_LIGHT };
        self.is_open = false;
        self.place = 0;
        self.output_count = 0;
        self.output_at = 0;
        self.remaining = match word >> 29 {
            1 => (word & 0xFFFF) * 2,
            2 if word & 1 != 0 => 64,
            2 => 32,
            3 => 64,
            _ => 0,
        };
    }

    /// Decodes until there is a macroblock to fetch, or nothing left to decode.
    fn run(&mut self, now: u64) {
        let had = self.input_count;
        while self.input_count > 0 && self.output_at >= self.output_count {
            let at = self.input_start as usize % INPUT;
            let half = self.input[at];
            if self.remaining == 0 {
                let next = self.input[(at + 1) % INPUT];
                self.input_start = (self.input_start + 2) % INPUT as u32;
                self.input_count = self.input_count.saturating_sub(2);
                self.start_command(u32::from(half) | u32::from(next) << 16);
                continue;
            }
            self.input_start = (self.input_start + 1) % INPUT as u32;
            self.input_count -= 1;
            self.remaining -= 1;
            match self.command >> 29 {
                1 => self.take(half, now),
                2 => {
                    let total = if self.command & 1 != 0 { 64 } else { 32 };
                    let at = (total - 1 - self.remaining as usize) * 2;
                    let table = &mut self.quantizers[at / 64];
                    table[at % 64..at % 64 + 2].copy_from_slice(&half.to_le_bytes());
                }
                _ => self.scale[(63 - self.remaining as usize) & 63] = half as i16,
            }
        }
        if self.input_count < had && self.input_count < ENOUGH {
            self.due = self.due.min(now);
        }
    }

    /// A halfword of a block.
    fn take(&mut self, half: u16, now: u64) {
        let value = i32::from((half << 6) as i16 >> 6);
        if !self.is_open {
            if half == END {
                return;
            }
            self.is_open = true;
            self.values = [0; 64];
            self.place = 0;
            self.factor = (half >> 10) as u8;
            self.put(value * i32::from(self.quantizer()[0]), value);
            return;
        }
        let place = u32::from(self.place) + u32::from(half >> 10) + 1;
        if place < 64 {
            self.place = place as u8;
            let factor = i32::from(self.quantizer()[place as usize]) * i32::from(self.factor);
            self.put((value * factor + 4) >> 3, value);
        }
        if place >= 63 {
            self.is_open = false;
            self.finish_block(now);
        }
    }

    fn quantizer(&self) -> &[u8; 64] {
        &self.quantizers[usize::from(self.block < FIRST_LIGHT)]
    }

    fn put(&mut self, scaled: i32, plain: i32) {
        let place = usize::from(self.place & 63);
        let (place, value) = if self.factor == 0 {
            (place, plain * 2)
        } else {
            (usize::from(PLACES[place]), scaled)
        };
        self.values[place] = value.clamp(-0x400, 0x3FF) as i16;
    }

    /// From frequencies to pixels: twice the same product of matrices.
    fn transform(&self) -> [i8; 64] {
        let mut source = self.values.map(i32::from);
        // The first product keeps three more bits, which comes closest to the hardware.
        for shift in [10, 16] {
            let mut target = [0; 64];
            for x in 0..8 {
                for y in 0..8 {
                    let sum: i32 = (0..8)
                        .map(|z| source[y + z * 8] * i32::from(self.scale[x + z * 8] >> 3))
                        .sum();
                    target[x + y * 8] = (sum + (1 << (shift - 1))) >> shift;
                }
            }
            source = target;
        }
        // Nine bits remain, and of these the ones that fit.
        source.map(|value| ((value << 23) >> 23).clamp(-128, 127) as i8)
    }

    fn finish_block(&mut self, now: u64) {
        let pixels = self.transform();
        let mut blocks = 1;
        if self.block < FIRST_LIGHT {
            self.colors[usize::from(self.block)] = pixels;
            self.block += 1;
            return;
        }
        if !self.is_colored() {
            self.write_gray(&pixels);
        } else {
            self.write_colored(&pixels);
            if self.block < LAST_LIGHT {
                self.block += 1;
                return;
            }
            self.block = RED;
            blocks = 6;
        }
        self.output_count = self.output_size();
        self.output_at = 0;
        self.output_ready = self.output_ready.max(now) + blocks * BLOCK_TIME;
        self.due = self.due.min(self.output_ready);
    }

    /// What turns signed values into unsigned ones.
    fn sign(&self) -> u8 {
        if self.command & 1 << 26 != 0 {
            0
        } else {
            0x80
        }
    }

    fn write_gray(&mut self, pixels: &[i8; 64]) {
        let sign = self.sign();
        let gray = pixels.map(|pixel| pixel as u8 ^ sign);
        if self.depth() == depth::BITS_8 {
            for (word, bytes) in self.output.iter_mut().zip(gray.as_chunks::<4>().0) {
                *word = u32::from_le_bytes(*bytes);
            }
        } else {
            for (word, pixels) in self.output.iter_mut().zip(gray.as_chunks::<8>().0) {
                *word = pixels
                    .iter()
                    .rev()
                    .fold(0, |word, &pixel| word << 4 | u32::from(pixel >> 4));
            }
        }
    }

    /// Joins a block of light with its quarter of the color blocks.
    fn write_colored(&mut self, light: &[i8; 64]) {
        let n = usize::from(self.block - FIRST_LIGHT) & 3;
        let sign = self.sign();
        let mut bytes = [0; 192];
        for (i, &light) in light.iter().enumerate() {
            let (x, y) = (i % 8, i / 8);
            let at = (n % 2 * 8 + x) / 2 + (n / 2 * 8 + y) / 2 * 8;
            let [red, blue] = [0, 1].map(|color| i32::from(self.colors[color][at]));
            let light = i32::from(light);
            let parts = [
                (359 * red + 0x80) >> 8,
                (-88 * blue - 183 * red + 0x80) >> 8,
                (454 * blue + 0x80) >> 8,
            ];
            for (byte, part) in bytes[i * 3..i * 3 + 3].iter_mut().zip(parts) {
                *byte = (light + part).clamp(-128, 127) as i8 as u8 ^ sign;
            }
        }
        if self.depth() == depth::BITS_24 {
            let target = &mut self.output[n * 48..n * 48 + 48];
            for (word, bytes) in target.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *word = u32::from_le_bytes(*bytes);
            }
            return;
        }
        let mask = (self.command >> 25 & 1) << 15;
        let target = &mut self.output[n * 32..n * 32 + 32];
        for (word, pair) in target.iter_mut().zip(bytes.as_chunks::<6>().0) {
            let pixel = |at: usize| {
                let [r, g, b] = [0, 1, 2].map(|i| ((u32::from(pair[at + i]) + 4) >> 3).min(31));
                r | g << 5 | b << 10 | mask
            };
            *word = pixel(0) | pixel(3) << 16;
        }
    }

    /// A word of pixels. The DMA controller puts the four blocks together, line by line.
    pub fn read(&mut self, puts_together: bool, now: u64) -> u32 {
        if self.output_at >= self.output_count {
            return 0;
        }
        let at = self.output_at as usize;
        let width = match self.depth() {
            _ if !puts_together || !self.is_colored() => 0,
            depth::BITS_24 => 6,
            _ => 4,
        };
        let at = if width == 0 {
            at
        } else {
            let (line, column) = (at / (2 * width), at % (2 * width));
            let block = line / 8 * 2 + column / width;
            (block * 8 + line % 8) * width + column % width
        };
        let word = self.output[at % OUTPUT];
        self.output_at += 1;
        if self.output_at >= self.output_count {
            self.run(now);
        }
        word
    }

    /// Brings values of a damaged state back into reach.
    pub fn repair(&mut self, clock: u64) {
        self.input_start %= INPUT as u32;
        self.input_count = self.input_count.min(INPUT as u32);
        self.output_count = self.output_count.min(OUTPUT as u32);
        self.output_ready = self.output_ready.min(clock + (1 << 20));
        self.remaining = match self.command >> 29 {
            1 => self.remaining.min(0x2_0000),
            2 if self.command & 1 == 0 => self.remaining.min(32),
            2 | 3 => self.remaining.min(64),
            _ => 0,
        };
        self.block = if self.is_colored() {
            self.block.min(LAST_LIGHT)
        } else {
            FIRST_LIGHT
        };
    }

    /// The time of what is under way, to bring a damaged one back into reach.
    pub fn time(&mut self) -> &mut u64 {
        &mut self.due
    }
}

impl Console {
    pub(crate) fn write_mdec(&mut self, address: u32, word: u32, now: u64) {
        if address & 4 == 0 {
            self.mdec.write(word, now);
        } else {
            self.mdec.write_control(word);
        }
        self.serve_mdec(now);
    }

    fn serve_mdec(&mut self, now: u64) {
        for n in [channel::MDEC_OUT, channel::MDEC_IN] {
            if self.dma.channels[n].due == NEVER {
                self.serve_dma(n, now);
            }
        }
    }

    pub(crate) fn run_mdec(&mut self, now: u64) {
        self.mdec.due = NEVER;
        if self.mdec.output_at < self.mdec.output_count && self.mdec.output_ready > now {
            self.mdec.due = self.mdec.output_ready;
        }
        self.serve_mdec(now);
    }
}
