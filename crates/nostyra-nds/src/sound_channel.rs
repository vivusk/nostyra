//! One of the 16 voices: reads its samples from memory at its own pace.

use nostyra_core_kit::state_fields;

use crate::console::ARM7;
use crate::memory::Memory;
use crate::sound_decoder::Decoder;

/// A sample of the output lasts this many ticks of the channels' timers (16.76 MHz).
pub const TICKS: u32 = 512;
/// The mixer takes no more than a million samples a second.
const SHORTEST: u32 = 16;

const RUNS: u32 = 1 << 31;
const HOLDS: u32 = 1 << 15;

/// Repeat modes and formats in SOUNDxCNT.
const LOOP: u32 = 1;
const ONE_SHOT: u32 = 2;
const PCM8: u32 = 0;
const PCM16: u32 = 1;
const ADPCM: u32 = 2;
const PSG: u32 = 3;

/// Shorter sounds never begin, and never end.
const FEWEST_WORDS: u32 = 4;
/// Words are read from memory in blocks, long before they are heard. A sound that is captured
/// into the same place at the same time therefore comes out one round later.
const BLOCK: u8 = 4;
const QUEUE: usize = 2 * BLOCK as usize;
/// The first word of an ADPCM sound holds start values in place of 8 samples.
const HEADER: u32 = 8;
const LOUD: i16 = 0x7FFF;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Channel {
    /// SOUNDxCNT, SAD, TMR, PNT and LEN.
    control: u32,
    source: u32,
    timer: u16,
    loop_start: u16,
    length: u32,
    /// Ticks until the next sample.
    until: u32,
    /// Samples until the sound begins.
    delay: u8,
    /// It has ended, but its last sample is still heard.
    fades: bool,
    /// Number of the next sample.
    position: u32,
    level: i16,
    word: u32,
    /// Words that were read ahead: where the first one is, how many, and which one follows.
    queue: [u32; QUEUE],
    first: u8,
    queued: u8,
    to_read: u32,
    decoder: Decoder,
    /// The same at the beginning of the loop.
    at_loop: Decoder,
    noise: u16,
}

state_fields!(Channel: control, source, timer, loop_start, length, until, delay, fades, position,
    level, word, queue, first, queued, to_read, decoder, at_loop, noise);

/// 7 bits of volume or panning: 127 counts as 128.
pub fn share(value: u32) -> i32 {
    let value = value & 127;
    (value + u32::from(value == 127)) as i32
}

impl Channel {
    /// `value` lies where it belongs in the word at `offset`; `mask` has the written bits.
    /// `ago` is how many ticks the mixer is behind.
    pub fn write(&mut self, offset: u32, value: u32, mask: u32, ago: u32) {
        let put = |target: &mut u32, allowed: u32| {
            *target = (*target & !mask | value & mask) & allowed;
        };
        match offset & 15 {
            0 => {
                let was_running = self.runs();
                put(&mut self.control, 0xFF7F_837F);
                let holds = self.control & HOLDS != 0;
                match (was_running, self.runs()) {
                    (false, true) => self.start(holds, ago),
                    (true, false) => (self.fades, self.level) = (false, 0),
                    (false, false) if !self.fades && !holds => self.level = 0,
                    _ => {}
                }
            }
            4 => put(&mut self.source, 0x07FF_FFFC),
            8 => {
                let mut both = u32::from(self.timer) | u32::from(self.loop_start) << 16;
                put(&mut both, u32::MAX);
                (self.timer, self.loop_start) = (both as u16, (both >> 16) as u16);
            }
            _ => put(&mut self.length, 0x3F_FFFF),
        }
    }

    pub fn control(&self) -> u32 {
        self.control
    }

    fn runs(&self) -> bool {
        self.control & RUNS != 0
    }

    /// It makes a sound or will do so.
    pub fn is_active(&self) -> bool {
        self.runs() || self.fades
    }

    pub fn is_silent(&self) -> bool {
        !self.is_active() && self.level == 0
    }

    fn format(&self) -> u32 {
        self.control >> 29 & 3
    }

    /// Ticks from sample to sample.
    pub fn period(&self) -> u32 {
        (0x1_0000 - u32::from(self.timer)).max(SHORTEST)
    }

    /// Left and right.
    pub fn panning(&self) -> [i32; 2] {
        let right = share(self.control >> 16);
        [128 - right, right]
    }

    fn start(&mut self, holds: bool, ago: u32) {
        self.until = self.period() + ago;
        self.fades = false;
        (self.position, self.to_read, self.queued) = (0, 0, 0);
        self.noise = 0x7FFF;
        if !holds {
            self.level = 0;
        }
        self.delay = match self.format() {
            PSG => 1,
            ADPCM => 3 + HEADER as u8,
            _ => 3,
        };
    }

    pub fn repair(&mut self) {
        self.until = self.until.min(0x1_0000 + TICKS);
        self.noise &= 0x7FFF;
        self.first %= QUEUE as u8;
        self.queued = self.queued.min(QUEUE as u8);
        self.decoder.repair();
        self.at_loop.repair();
    }

    /// Plays on. Gives for each sample of the output the average, with 8 fraction bits and
    /// after the volume.
    pub fn play(&mut self, number: usize, memory: &Memory, output: &mut [i32]) {
        match self.format() {
            PCM8 => self.play_as::<PCM8>(number, memory, output),
            PCM16 => self.play_as::<PCM16>(number, memory, output),
            ADPCM => self.play_as::<ADPCM>(number, memory, output),
            _ => self.play_as::<PSG>(number, memory, output),
        }
        let volume = share(self.control);
        let divider = [0, 1, 2, 4][(self.control >> 8 & 3) as usize];
        for level in output {
            // 9 fraction bits, 4 are left, 11 with the volume.
            *level = ((*level >> 5) * volume) >> (divider + 3);
        }
    }

    fn play_as<const FORMAT: u32>(&mut self, number: usize, memory: &Memory, output: &mut [i32]) {
        let period = self.period();
        for sum in output {
            let mut left = TICKS;
            *sum = 0;
            while self.until <= left && self.is_active() {
                *sum += i32::from(self.level) * self.until as i32;
                left -= self.until;
                self.until = period;
                self.advance::<FORMAT>(number, memory);
            }
            *sum += i32::from(self.level) * left as i32;
            self.until = self.until.saturating_sub(left);
        }
    }

    /// Length in words, and the first word of the loop.
    fn words(&self) -> [u32; 2] {
        // The header does not belong to the loop.
        let least = u32::from(self.format() == ADPCM);
        let loop_start = u32::from(self.loop_start);
        [
            loop_start.saturating_add(self.length),
            loop_start.max(least),
        ]
    }

    /// Reads ahead, if there is room for a block.
    fn read_ahead(&mut self, memory: &Memory) {
        if self.queued > BLOCK {
            return;
        }
        let [words, loop_start] = self.words();
        for _ in 0..BLOCK {
            if self.to_read >= words && self.control >> 27 & 3 == LOOP {
                self.to_read = loop_start;
            }
            let address = self.source.wrapping_add(self.to_read.wrapping_mul(4));
            let bytes = memory.load::<ARM7, 4>(address);
            let word = bytes.map_or(0, |(bytes, _)| u32::from_le_bytes(bytes));
            self.queue[usize::from(self.first + self.queued) % QUEUE] = word;
            self.queued += 1;
            self.to_read = self.to_read.wrapping_add(1);
        }
    }

    fn next_word(&mut self, memory: &Memory) -> u32 {
        let word = self.queue[usize::from(self.first) % QUEUE];
        self.first = (self.first + 1) % QUEUE as u8;
        self.queued = self.queued.saturating_sub(1);
        self.read_ahead(memory);
        word
    }

    /// The next sample.
    fn advance<const FORMAT: u32>(&mut self, number: usize, memory: &Memory) {
        if self.fades {
            self.fades = false;
            if self.control & HOLDS == 0 {
                self.level = 0;
            }
            return;
        }
        if self.delay > 1 {
            self.delay -= 1;
            self.level = 0;
            if FORMAT != PSG {
                self.read_ahead(memory);
            }
            return;
        }
        let position = self.position;
        if FORMAT == PSG {
            self.level = self.next_wave(number);
            return;
        }
        // How many samples a word has, as a power of 2.
        let shift = 2 - FORMAT.min(1) + 2 * u32::from(FORMAT == ADPCM);
        let [words, loop_start] = self.words();
        if words < FEWEST_WORDS {
            return;
        }
        let part = position & ((1 << shift) - 1);
        if part == 0 {
            self.word = self.next_word(memory);
        }
        let loop_start = loop_start << shift;
        self.level = match FORMAT {
            PCM8 => ((self.word >> (8 * part)) as u8 as i16) << 8,
            PCM16 => (self.word >> (16 * part)) as i16,
            _ => {
                if position < HEADER {
                    self.decoder = Decoder::new(self.word);
                    self.at_loop = self.decoder;
                    self.position = HEADER;
                    self.word = self.next_word(memory);
                }
                if self.position == loop_start {
                    self.at_loop = self.decoder;
                }
                self.decoder.take(self.word >> (4 * (self.position & 7)));
                self.decoder.value
            }
        };
        self.position = self.position.wrapping_add(1);
        if self.position >= words << shift {
            match self.control >> 27 & 3 {
                LOOP => {
                    self.position = loop_start;
                    if FORMAT == ADPCM {
                        self.decoder = self.at_loop;
                    }
                }
                ONE_SHOT => {
                    self.control &= !RUNS;
                    self.fades = true;
                }
                _ => {}
            }
        }
    }

    /// Rectangles come from channels 8 to 13, noise from the last two.
    fn next_wave(&mut self, number: usize) -> i16 {
        let is_high = match number {
            8..=13 => {
                let duty = self.control >> 24 & 7;
                let at = self.position & 7;
                self.position = at + 1;
                duty != 7 && at >= 7 - duty
            }
            14.. => {
                let carry = self.noise & 1 != 0;
                self.noise = self.noise >> 1 ^ if carry { 0x6000 } else { 0 };
                !carry
            }
            _ => return 0,
        };
        if is_high {
            LOUD
        } else {
            -LOUD
        }
    }
}
