//! The wave channel: 32 samples of four bits, played in a loop.

use nostyra_core_kit::state_fields;

use super::envelope::Length;
use super::synth::{level, Synth};
use super::Model;

/// Clocks per sample below which a whole period is far above hearing.
const ULTRASONIC: u32 = 4;
/// The Game Boy's processor reaches the samples only right when the channel reads one.
const OPEN: u64 = 2;

pub struct Wave {
    pub enabled: bool,
    pub length: Length,
    converter_on: bool,
    volume: u8,
    frequency: u16,
    timer: u32,
    position: u8,
    /// The byte last read, which goes on playing until the next one.
    buffer: u8,
    fetched: u64,
    samples: [u8; 16],
}

state_fields!(Wave: enabled, length, converter_on, volume, frequency, timer, position, buffer,
    fetched, samples);

impl Default for Wave {
    fn default() -> Self {
        Self {
            enabled: false,
            length: Length::new(256),
            converter_on: false,
            volume: 0,
            frequency: 0,
            timer: 4096,
            position: 0,
            buffer: 0,
            fetched: 0,
            samples: [0; 16],
        }
    }
}

impl Wave {
    pub fn power_off(&mut self) {
        *self = Self {
            samples: self.samples,
            ..Self::default()
        };
    }

    /// For states from damaged files.
    pub fn repair_times(&mut self) {
        self.timer = self.timer.min(1 << 14);
    }

    /// For states from damaged files.
    pub fn repair(&mut self) {
        self.frequency &= 0x7FF;
        self.position &= 31;
    }

    fn period(&self) -> u32 {
        2 * (2048 - u32::from(self.frequency & 0x7FF))
    }

    /// Bits by which the volume setting shifts samples down.
    fn shift(&self) -> u8 {
        [4, 0, 1, 2][usize::from(self.volume & 3)]
    }

    fn sample(&self) -> u8 {
        let byte = self.buffer;
        (if self.position & 1 == 0 {
            byte >> 4
        } else {
            byte & 0xF
        }) >> self.shift()
    }

    pub fn digital(&self) -> u8 {
        if self.enabled {
            self.sample()
        } else {
            0
        }
    }

    pub fn output(&self) -> i32 {
        if !self.converter_on {
            return 0;
        }
        if self.enabled && self.period() < ULTRASONIC {
            let sum: i32 = self
                .samples
                .iter()
                .flat_map(|&byte| [byte >> 4, byte & 0xF])
                .map(|sample| level(sample >> self.shift()))
                .sum();
            return sum / 32;
        }
        level(self.digital())
    }

    pub fn run(&mut self, from: u64, to: u64, synth: &mut Synth) {
        if !self.enabled {
            return;
        }
        let period = self.period();
        let time = (to - from) as u32;
        if time < self.timer {
            self.timer -= time;
            return;
        }
        if synth.is_silent(2) || self.volume == 0 || period < ULTRASONIC {
            let after = time - self.timer;
            self.position = (u32::from(self.position) + 1 + after / period) as u8 & 31;
            self.timer = period - after % period;
            self.fetched = to - u64::from(after % period);
            self.buffer = self.samples[usize::from(self.position / 2)];
            return;
        }
        let shift = self.shift();
        let mut at = from + u64::from(self.timer);
        while at <= to {
            self.position = (self.position + 1) & 31;
            let byte = self.samples[usize::from(self.position / 2)];
            let sample = byte >> (4 * (!self.position & 1)) & 0xF;
            synth.set(2, at, level(sample >> shift));
            at += u64::from(period);
        }
        self.buffer = self.samples[usize::from(self.position / 2)];
        self.fetched = at - u64::from(period);
        self.timer = (at - to) as u32;
    }

    pub fn write(&mut self, register: u8, value: u8, between: bool, clock: u64, model: Model) {
        match register {
            0 => {
                self.converter_on = value & 0x80 != 0;
                self.enabled &= self.converter_on;
            }
            1 => self.length.set(value),
            2 => self.volume = value >> 5 & 3,
            3 => self.frequency = self.frequency & 0x700 | u16::from(value),
            _ => {
                self.frequency = self.frequency & 0xFF | u16::from(value & 7) << 8;
                self.length.control(value, between, &mut self.enabled);
                if value & 0x80 != 0 {
                    if model == Model::GameBoy && self.enabled && self.timer == 2 {
                        self.scramble();
                    }
                    self.enabled = self.converter_on;
                    self.position = 0;
                    self.timer = self.period() + 6;
                    self.fetched = clock.wrapping_sub(OPEN);
                }
            }
        }
    }

    /// Restarting the Game Boy's channel just as it reads a sample damages the first bytes.
    fn scramble(&mut self) {
        let at = usize::from(self.position.div_ceil(2) & 0xF);
        if at < 4 {
            self.samples[0] = self.samples[at];
        } else {
            self.samples.copy_within(at & !3..(at & !3) + 4, 0);
        }
    }

    /// While the channel plays, the processor sees the byte being played.
    fn slot(&self, register: u8, clock: u64, model: Model) -> Option<usize> {
        if !self.enabled {
            Some(usize::from(register & 0xF))
        } else if model == Model::Color || clock.wrapping_sub(self.fetched) < OPEN {
            Some(usize::from((self.position / 2) & 0xF))
        } else {
            None
        }
    }

    pub fn read_ram(&self, register: u8, clock: u64, model: Model) -> u8 {
        self.slot(register, clock, model)
            .map_or(0xFF, |at| self.samples[at])
    }

    pub fn write_ram(&mut self, register: u8, value: u8, clock: u64, model: Model) {
        if let Some(at) = self.slot(register, clock, model) {
            self.samples[at] = value;
        }
    }
}
