//! The picture decoder: takes a stream of MPEG video and gives macroblocks. It works on one
//! command at a time, as far as its input and output let it.

mod bits;
mod colour;
mod macroblock;
mod tables;
mod transform;

use crate::console::{Console, Event};
use crate::dma::{FROM_IPU, TO_IPU};
use bits::Bits;
use colour::{Limits, PIXELS, SAMPLES};
use macroblock::{Decoder, Outcome};
use std::collections::VecDeque;
use tables::tables;

const LINE: u32 = 8;

/// Bits of the control register.
mod control {
    pub const WRONG: u32 = 1 << 14;
    pub const START_CODE: u32 = 1 << 15;
    pub const OTHER_SCAN: u32 = 1 << 20;
    pub const OTHER_CODES: u32 = 1 << 21;
    pub const OTHER_SCALES: u32 = 1 << 22;
    pub const OLD: u32 = 1 << 23;
    pub const RESET: u32 = 1 << 30;
    pub const BUSY: u32 = 1 << 31;
    /// What programs may set.
    pub const FREE: u32 = 0x07F3_0000;
}

/// Quadwords that the output holds before the decoder waits.
const OUTPUT: usize = 8;
/// Cycles for a macroblock. Not measured: as long as 384 samples take at one a cycle of
/// the bus, which leaves a film a tenth of the time it has.
const MACROBLOCK_TIME: u64 = 768;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Doing {
    Nothing,
    /// Many macroblocks to colours, or one to samples.
    Many,
    One,
    Codes,
    Look,
    Weights,
    Palette,
    Convert,
    Pack,
}

kept_choice!(Doing {
    0 Nothing,
    1 Many,
    2 One,
    3 Codes,
    4 Look,
    5 Weights,
    6 Palette,
    7 Convert,
    8 Pack,
});

pub struct Ipu {
    control: u32,
    /// The answer to a command that reads.
    result: u32,
    command: u32,
    doing: Doing,
    /// Bits to leave out first.
    skip: u32,
    /// Macroblocks or bytes that the command still has to do.
    left: u32,
    bits: Bits,
    pub out: VecDeque<[u8; 16]>,
    decoder: Decoder,
    /// Quantiser weights, by row: without motion, with motion.
    weights: [[u8; 64]; 2],
    palette: [u16; 16],
    limits: Limits,
    /// Bytes that came for a command that takes many.
    taken: Vec<u8>,
}

kept!(Ipu {
    control,
    result,
    command,
    doing,
    skip,
    left,
    bits,
    out,
    decoder,
    weights,
    palette,
    limits,
    taken
});

impl Default for Ipu {
    fn default() -> Self {
        Self {
            control: 0,
            result: 0,
            command: 0,
            doing: Doing::Nothing,
            skip: 0,
            left: 0,
            bits: Bits::default(),
            out: VecDeque::new(),
            decoder: Decoder::default(),
            weights: [[16; 64]; 2],
            palette: [0; 16],
            limits: Limits::default(),
            taken: Vec::new(),
        }
    }
}

/// Why it stopped working.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pause {
    Dry,
    Full,
    /// A macroblock is done; the next takes time.
    Worked,
    Done,
}

impl Ipu {
    pub fn is_possible(&self) -> bool {
        self.bits.is_possible()
            && self.decoder.is_possible()
            && self.skip < 64
            && self.left <= 0x7FF
            && self.taken.len() <= PIXELS * 4
    }

    fn busy(&self) -> bool {
        self.doing != Doing::Nothing
    }

    fn begin(&mut self, command: u32) {
        self.command = command;
        self.control &= !(control::WRONG | control::START_CODE);
        self.taken.clear();
        self.skip = command & 63;
        self.left = 0;
        let option = |bit: u32| command >> bit & 1 != 0;
        let scale = (command >> 16 & 31) as u8;
        if command >> 28 != 0 {
            self.bits.begin();
        }
        self.doing = match command >> 28 {
            0 => {
                self.bits.clear(command & 127);
                Doing::Nothing
            }
            1 => {
                self.decoder.begin_many(scale, option(24), self.control);
                Doing::Many
            }
            2 => {
                let about = [option(27), option(26), option(25)];
                self.decoder.begin_one(about, scale, self.control);
                self.left = 1;
                Doing::One
            }
            3 => Doing::Codes,
            4 => Doing::Look,
            5 => {
                self.left = 64;
                Doing::Weights
            }
            6 => {
                (self.left, self.skip) = (32, 0);
                Doing::Palette
            }
            kind @ (7 | 8) => {
                (self.left, self.skip) = (command & 0x7FF, 0);
                match (self.left, kind) {
                    (0, _) => Doing::Nothing,
                    (_, 7) => Doing::Convert,
                    _ => Doing::Pack,
                }
            }
            9 => {
                self.limits = Limits(command as u16 & 0x1FF, (command >> 16) as u16 & 0x1FF);
                Doing::Nothing
            }
            _ => Doing::Nothing,
        };
    }

    /// Works until something stops it.
    fn work(&mut self) -> Pause {
        if self.doing == Doing::Nothing {
            return Pause::Done;
        }
        if self.out.len() > OUTPUT {
            return Pause::Full;
        }
        if self.skip > 0 {
            if self.bits.skip(self.skip as usize).is_none() {
                return Pause::Dry;
            }
            self.skip = 0;
        }
        let pause = match self.doing {
            Doing::Many | Doing::One => self.decode(),
            Doing::Codes => self.read_code(),
            Doing::Look => {
                if self.bits.left() < 32 {
                    Pause::Dry
                } else {
                    self.result = self.bits.peek();
                    Pause::Done
                }
            }
            _ => self.take_bytes(),
        };
        if pause == Pause::Done {
            self.doing = Doing::Nothing;
        }
        pause
    }

    fn decode(&mut self) -> Pause {
        let decoder = &mut self.decoder;
        let outcome = decoder.run(&mut self.bits, &mut self.control, &self.weights);
        match outcome {
            Outcome::Dry if self.doing == Doing::One && self.left == 0 => {
                // The macroblock is out; there is just nothing behind it yet.
                Pause::Done
            }
            Outcome::Dry => Pause::Dry,
            Outcome::Over => Pause::Done,
            Outcome::Whole if self.doing == Doing::One => {
                self.tell_pattern();
                let samples = self.decoder.samples;
                for part in samples.as_chunks::<8>().0 {
                    let mut quad = [0; 16];
                    for (to, sample) in quad.as_chunks_mut::<2>().0.iter_mut().zip(part) {
                        *to = sample.to_le_bytes();
                    }
                    self.out.push_back(quad);
                }
                self.left = 0;
                Pause::Worked
            }
            Outcome::Whole => {
                self.tell_pattern();
                let samples = self
                    .decoder
                    .samples
                    .map(|sample| sample.clamp(0, 255) as u8);
                self.give_colours(&samples);
                Pause::Worked
            }
        }
    }

    /// Which blocks of the macroblock were in the stream.
    fn tell_pattern(&mut self) {
        self.control = self.control & !0x3F00 | self.decoder.pattern() << 8;
    }

    fn give_colours(&mut self, samples: &[u8; SAMPLES]) {
        let mut pixels = colour::colours(samples, self.limits);
        let option = |bit: u32| self.command >> bit & 1 != 0;
        if self.doing == Doing::Many && option(25) {
            for pixel in &mut pixels {
                for part in &mut pixel[..3] {
                    *part ^= 0x80;
                }
            }
        }
        if option(27) {
            self.give_fewer(&colour::fewer(&pixels, option(26)));
        } else {
            self.give(pixels.as_flattened());
        }
    }

    fn give_fewer(&mut self, pixels: &[u16; PIXELS]) {
        let bytes: Vec<u8> = pixels
            .iter()
            .flat_map(|pixel| pixel.to_le_bytes())
            .collect();
        self.give(&bytes);
    }

    fn give(&mut self, bytes: &[u8]) {
        self.out.extend(bytes.as_chunks::<16>().0);
    }

    fn read_code(&mut self) -> Pause {
        let tables = tables();
        let kind = self.command >> 26 & 3;
        let codes = match kind {
            0 => &tables.address,
            1 => &tables.types[(self.control >> 24 & 7).clamp(1, 4) as usize - 1],
            2 => &tables.motion,
            _ => &tables.dual,
        };
        let next = self.bits.peek();
        let code = codes.find(next);
        let (mut length, mut value) = (u32::from(code.bits), i32::from(code.value));
        if length == 0 {
            if self.bits.left() < 16 {
                return Pause::Dry;
            }
            self.control |= control::WRONG;
            self.result = 0;
            return Pause::Done;
        }
        if kind == 2 && value != 0 {
            if next << length >> 31 != 0 {
                value = -value;
            }
            length += 1;
        }
        if self.bits.skip(length as usize).is_none() {
            return Pause::Dry;
        }
        self.result = value as u32 & 0xFFFF | length << 16;
        Pause::Done
    }

    /// Commands that take a number of bytes, as they are.
    fn take_bytes(&mut self) -> Pause {
        let wanted = match self.doing {
            Doing::Convert => SAMPLES,
            Doing::Pack => PIXELS * 4,
            _ => self.left as usize,
        };
        let mut part = [0; 256];
        while self.taken.len() < wanted {
            let count = (wanted - self.taken.len()).min(256);
            let count = self.bits.take_bytes(&mut part[..count]);
            if count == 0 {
                return Pause::Dry;
            }
            self.taken.extend_from_slice(&part[..count]);
        }
        let taken = std::mem::take(&mut self.taken);
        match self.doing {
            Doing::Weights => {
                let to = &mut self.weights[(self.command >> 27 & 1) as usize];
                // They come in the order of the first scan, as they do in a stream.
                for (place, weight) in tables::SCANS[0].iter().zip(&taken) {
                    to[usize::from(*place)] = *weight;
                }
                return Pause::Done;
            }
            Doing::Palette => {
                for (to, from) in self.palette.iter_mut().zip(taken.as_chunks::<2>().0) {
                    *to = u16::from_le_bytes(*from);
                }
                return Pause::Done;
            }
            Doing::Convert => {
                if let Ok(samples) = taken[..].try_into() {
                    self.give_colours(samples);
                }
            }
            _ => {
                let mut pixels = [[0; 4]; PIXELS];
                pixels.copy_from_slice(taken.as_chunks::<4>().0);
                let fewer = colour::fewer(&pixels, self.command >> 26 & 1 != 0);
                if self.command >> 27 & 1 != 0 {
                    self.give_fewer(&fewer);
                } else {
                    let nearest = colour::nearest(&fewer, &self.palette);
                    self.give(&nearest);
                }
            }
        }
        self.left -= 1;
        if self.left == 0 {
            Pause::Done
        } else {
            Pause::Worked
        }
    }
}

impl Console {
    pub fn read_ipu(&mut self, at: u32) -> u64 {
        let ipu = &self.ipu;
        let busy = ipu.busy();
        match at & 0xF0 {
            0x00 => u64::from(ipu.result) | u64::from(busy) << 63,
            0x10 => {
                let out = ipu.out.len().min(OUTPUT) as u32;
                let state = ipu.bits.queued() | out << 4 | if busy { control::BUSY } else { 0 };
                u64::from(ipu.control | state)
            }
            0x20 => u64::from(ipu.bits.place()),
            _ => {
                let few = ipu.bits.left() < 32;
                u64::from(ipu.bits.peek()) | u64::from(few || busy) << 63
            }
        }
    }

    pub fn write_ipu(&mut self, at: u32, value: u32) {
        match at & 0xF0 {
            0x00 => {
                self.ipu.begin(value);
                self.ipu_goes_on();
            }
            0x10 => {
                let ipu = &mut self.ipu;
                if value & control::RESET != 0 {
                    let was_busy = ipu.busy();
                    *ipu = Ipu {
                        weights: ipu.weights,
                        palette: ipu.palette,
                        ..Ipu::default()
                    };
                    self.plan(Event::Ipu as usize, u64::MAX);
                    if was_busy {
                        self.interrupt(LINE);
                    }
                }
                let ipu = &mut self.ipu;
                ipu.control = ipu.control & !control::FREE | value & control::FREE;
            }
            _ => {}
        }
    }

    pub fn feed_ipu(&mut self, data: &[u8]) {
        self.ipu.bits.push(data);
        self.ipu_goes_on();
    }

    /// The oldest quadword of the output.
    pub fn take_from_ipu(&mut self) -> [u8; 16] {
        let quad = self.ipu.out.pop_front().unwrap_or_default();
        self.ipu_goes_on();
        quad
    }

    /// There is input or room for output, a new command, or the last macroblock is over.
    pub fn ipu_goes_on(&mut self) {
        loop {
            let filled = self.fill_ipu();
            let was_busy = self.ipu.busy();
            // A macroblock that is being worked on takes its time.
            let waits = self.events_at(Event::Ipu) != u64::MAX;
            let pause = if waits {
                Pause::Worked
            } else {
                self.ipu.work()
            };
            let emptied = self.empty_ipu();
            match pause {
                Pause::Done => {
                    if was_busy {
                        self.interrupt(LINE);
                    }
                    self.fill_ipu();
                    return;
                }
                Pause::Worked => {
                    if !waits {
                        let next = self.now() + MACROBLOCK_TIME;
                        self.plan(Event::Ipu as usize, next);
                    }
                    return;
                }
                Pause::Dry if filled || self.fill_ipu() => {}
                Pause::Full if emptied => {}
                Pause::Dry | Pause::Full => return,
            }
        }
    }

    /// Moves what the DMA controller has for the input. False if that is nothing.
    fn fill_ipu(&mut self) -> bool {
        let mut moved = false;
        while self.channel_runs(TO_IPU) {
            let room = self.ipu.bits.room() as u32;
            let channel = self.dma.channels[TO_IPU];
            if channel.qwc == 0 {
                if !self.next_part(TO_IPU) {
                    self.finish_channel(TO_IPU);
                    break;
                }
                continue;
            }
            let count = channel.qwc.min(room);
            if count == 0 {
                break;
            }
            let bytes = count as usize * 16;
            let data = self.stretch(channel.madr, bytes).map(|data| data.to_vec());
            let data = data.unwrap_or_else(|| vec![0; bytes]);
            self.ipu.bits.push(&data);
            let channel = &mut self.dma.channels[TO_IPU];
            channel.qwc -= count;
            channel.madr = channel.madr.wrapping_add(count * 16);
            moved = true;
            if channel.qwc == 0 && !self.next_part(TO_IPU) {
                self.finish_channel(TO_IPU);
                break;
            }
        }
        moved
    }

    fn empty_ipu(&mut self) -> bool {
        let mut moved = false;
        if self.channel_runs(FROM_IPU) {
            let channel = self.dma.channels[FROM_IPU];
            let count = channel.qwc.min(self.ipu.out.len() as u32);
            if count > 0 {
                let data: Vec<[u8; 16]> = self.ipu.out.drain(..count as usize).collect();
                if let Some(to) = self.stretch(channel.madr, count as usize * 16) {
                    to.copy_from_slice(data.as_flattened());
                }
                self.memory_changed(channel.madr, count * 16);
                let channel = &mut self.dma.channels[FROM_IPU];
                channel.qwc -= count;
                channel.madr = channel.madr.wrapping_add(count * 16);
                let end = channel.madr;
                if self.dma.ctrl >> 4 & 3 == 3 {
                    self.dma.stadr = end;
                }
                moved = true;
            }
            if self.dma.channels[FROM_IPU].qwc == 0 {
                self.finish_channel(FROM_IPU);
            }
        }
        moved
    }
}
