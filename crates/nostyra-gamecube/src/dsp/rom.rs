//! Stands in for the processor's built-in program and its table, which are Nintendo's and
//! not here. What a game's sound program needs of them shows in how it calls them.

use std::f64::consts::PI;

use nostyra_core_kit::state_codec::{StateCodec, StateItem};

use super::bus::{words_from, Bus};
use super::core::{exception, Core};

pub const FILTER_WORDS: usize = 0x800;

/// Where the built-in program is entered.
mod entry {
    pub const START: u16 = 0x8000;
    /// Not of the real one: it waits here for the words of the main processor.
    pub const LISTEN: u16 = 0x8001;
    /// Loads another program; the registers say from where.
    pub const LOAD: u16 = 0x80B5;
    pub const MIX_TWO: u16 = 0x80E7;
    pub const MIX: u16 = 0x81F9;
    pub const MIX_TWO_SLOPES: u16 = 0x8282;
    pub const MIX_SLOPE: u16 = 0x845D;
}

/// Samples that are mixed at once: a millisecond.
const PIECE: usize = 32;

/// The start-up program's memory: it reads pairs of words, what and the value.
#[derive(Default)]
pub struct Boot {
    what: Option<u32>,
    from: u32,
    to: u16,
    bytes: u16,
}

impl StateItem for Boot {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let (mut there, mut what) = (self.what.is_some(), self.what.unwrap_or(0));
        codec.item(&mut there);
        codec.item(&mut what);
        self.what = there.then_some(what);
        codec.item(&mut self.from);
        codec.item(&mut self.to);
        codec.item(&mut self.bytes);
    }
}

impl Core {
    /// Does one step of the built-in program; gives its cycles.
    pub fn run_rom(&mut self, bus: &mut Bus) -> i64 {
        match self.pc {
            entry::START => {
                bus.devices.boot = Boot::default();
                bus.devices.to_cpu.high = 0x8071;
                bus.devices.to_cpu.low = 0xFEED;
                self.pc = entry::LISTEN;
                16
            }
            entry::LISTEN => self.listen(bus),
            entry::LOAD => self.load_as_registers_say(bus),
            entry::MIX => self.mix(false, false),
            entry::MIX_TWO => self.mix(true, false),
            entry::MIX_SLOPE => self.mix(false, true),
            entry::MIX_TWO_SLOPES => self.mix(true, true),
            other => {
                bus.devices.note(other);
                self.pc = self.calls.pop();
                1
            }
        }
    }

    fn listen(&mut self, bus: &mut Bus) -> i64 {
        let devices = &mut *bus.devices;
        if !devices.to_dsp.is_full() {
            self.waiting = true;
            return 1;
        }
        let high = u32::from(devices.to_dsp.high) << 16;
        let word = high | u32::from(devices.to_dsp.take_low());
        let boot = &mut devices.boot;
        let Some(what) = boot.what.take() else {
            boot.what = Some(word);
            return 16;
        };
        match what {
            // Only the lower 31 bits of a word arrive.
            0x80F3_A001 => boot.from = word & 0x7FFF_FFFF,
            0x80F3_C002 => boot.to = word as u16,
            0x80F3_A002 => boot.bytes = word as u16,
            0x80F3_D001 => {
                let (from, to, bytes) = (boot.from, boot.to, boot.bytes);
                self.load_program(bus.ram, from, to, bytes);
                self.reset(word as u16);
                return i64::from(bytes) / 2;
            }
            _ => {}
        }
        16
    }

    fn load_program(&mut self, ram: &[u8], from: u32, to: u16, bytes: u16) {
        let start = (to as usize).min(self.program.len());
        let end = (start + bytes as usize / 2).min(self.program.len());
        words_from(ram, from, &mut self.program[start..end]);
        self.program_changed();
    }

    fn load_as_registers_say(&mut self, bus: &mut Bus) -> i64 {
        let long = |high: u16, low: u16| u32::from(high) << 16 | u32::from(low);
        let program = long(self.ix[0], self.ix[1]);
        self.load_program(bus.ram, program, self.ix[2], self.ix[3]);
        let data = long(self.ax_high[0], self.ax_low[0]);
        let start = (self.ax_high[1] as usize).min(self.data.len());
        let words = self.ax_low[1] as usize / 2;
        let end = (start + words).min(self.data.len());
        words_from(bus.ram, data, &mut self.data[start..end]);
        let cycles = i64::from(self.ix[3]) / 2 + words as i64;
        self.reset(self.ar[0]);
        cycles
    }

    fn data_word(&self, at: u16) -> u16 {
        self.data[at as usize % self.data.len()]
    }

    /// Adds a piece of a voice to one or two sums of 32 bits, each with its volume and,
    /// with slopes, with the volume's step from sample to sample. The program gets the
    /// last samples back: it lets them fade when the voice ends.
    fn mix(&mut self, both: bool, slopes: bool) -> i64 {
        let volumes = self.ar[1];
        let voice = [self.ar[0], self.ix[0]];
        let sums = [self.ar[2], self.ix[1]];
        let sides = if both { 2 } else { 1 };
        let mut last = [0u16; 2];
        for side in 0..sides {
            let volume_at = volumes.wrapping_add(side as u16 * 2);
            let mut volume = self.data_word(volume_at);
            let step = if slopes {
                self.data_word(volume_at.wrapping_add(1))
            } else {
                0
            };
            for i in 0..PIECE as u16 {
                let sample = self.data_word(voice[side].wrapping_add(i)) as i16;
                // 0x8000 leaves the sample as it is.
                let part = (i32::from(sample) * i32::from(volume)) >> 15;
                let at = sums[side].wrapping_add(i * 2);
                let old = u32::from(self.data_word(at)) << 16
                    | u32::from(self.data_word(at.wrapping_add(1)));
                let new = old.wrapping_add(part as u32);
                let words = self.data.len();
                self.data[at as usize % words] = (new >> 16) as u16;
                self.data[at.wrapping_add(1) as usize % words] = new as u16;
                last[side] = part as u16;
                volume = volume.wrapping_add(step);
            }
            if slopes {
                let words = self.data.len();
                self.data[volume_at as usize % words] = volume;
            }
        }
        self.changes += 1;
        self.ax_low[0] = last[0];
        self.ax_high[1] = last[1];
        self.pc = self.calls.pop();
        // A load, a product, a sum and two stores for each sample.
        (sides * PIECE * 5) as i64
    }

    pub fn start_over(&mut self) {
        self.reset(entry::START);
    }

    /// The main processor left a small program at the first place above its memory's
    /// usual addresses.
    pub fn start_at_first_program(&mut self, ram: &[u8]) {
        self.load_program(ram, 0x0100_0000, 0, 1024);
        self.reset(0);
    }

    pub fn call_from_cpu(&mut self) {
        self.pending |= 1 << exception::FROM_CPU;
    }
}

/// The table: filters for playing at another speed, and one that turns the phase. It is
/// calculated here, so the sound differs a little from the console's.
pub fn filters() -> Box<[u16; FILTER_WORDS]> {
    let mut table = Box::new([0u16; FILTER_WORDS]);
    // Three filters of four samples in 128 places between two samples, for sources up to
    // 8, 12 and 16 kHz.
    for (n, width) in [0.5, 0.75, 1.0].into_iter().enumerate() {
        for place in 0..128 {
            let between = f64::from(place) / 128.0;
            let weights: [f64; 4] = std::array::from_fn(|i| {
                let distance = i as f64 - 1.0 - between;
                sinc(distance * width) * cosine(distance * PI / 4.0).powi(2)
            });
            let sum: f64 = weights.iter().sum();
            for (i, weight) in weights.into_iter().enumerate() {
                table[n * 0x200 + place as usize * 4 + i] = fixed(weight / sum);
            }
        }
    }
    // 128 samples that turn every tone by a quarter of its length, for the voices behind.
    for i in 0..128 {
        let distance = f64::from(i) - 63.5;
        let window = cosine(distance * PI / 128.0).powi(2);
        table[0x6B4 + i as usize] = fixed(window / (PI * distance));
    }
    table
}

/// Made of sums and products alone, so that every platform gets the same table.
fn sine(x: f64) -> f64 {
    let (mut term, mut sum) = (x, x);
    for i in 1..20 {
        let i = f64::from(i) * 2.0;
        term *= -x * x / (i * (i + 1.0));
        sum += term;
    }
    sum
}

fn cosine(x: f64) -> f64 {
    sine(x + PI / 2.0)
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        sine(x * PI) / (x * PI)
    }
}

fn fixed(x: f64) -> u16 {
    (x * 32768.0).round().clamp(-32768.0, 32767.0) as i16 as u16
}
