//! Noise from a shift register of 15 or 7 bits.

use nostyra_core_kit::state_fields;

use super::envelope::{Envelope, Length};
use super::synth::{level, Synth};

const FULL: u16 = 0x7FFF;

pub struct Noise {
    pub enabled: bool,
    pub length: Length,
    pub envelope: Envelope,
    control: u8,
    timer: u32,
    bits: u16,
}

state_fields!(Noise: enabled, length, envelope, control, timer, bits);

impl Default for Noise {
    fn default() -> Self {
        Self {
            enabled: false,
            length: Length::new(64),
            envelope: Envelope::default(),
            control: 0,
            timer: 8,
            bits: FULL,
        }
    }
}

impl Noise {
    /// For states from damaged files.
    pub fn repair_times(&mut self) {
        self.timer = self.timer.min(1 << 21);
    }

    fn period(&self) -> u32 {
        let divider = match self.control & 7 {
            0 => 8,
            code => 16 * u32::from(code),
        };
        divider << (self.control >> 4)
    }

    /// The two slowest settings get no clock at all.
    fn is_clocked(&self) -> bool {
        self.control >> 4 < 14
    }

    pub fn digital(&self) -> u8 {
        if self.enabled && self.bits & 1 == 0 {
            self.envelope.volume
        } else {
            0
        }
    }

    pub fn output(&self) -> i32 {
        if self.envelope.converter_on() {
            level(self.digital())
        } else {
            0
        }
    }

    pub fn run(&mut self, from: u64, to: u64, synth: &mut Synth) {
        if !self.enabled || !self.is_clocked() {
            return;
        }
        let time = (to - from) as u32;
        if time < self.timer {
            self.timer -= time;
            return;
        }
        let period = self.period();
        let short = self.control & 8 != 0;
        let mut bits = self.bits;
        let mut shift = || {
            let new = (bits ^ bits >> 1) & 1;
            bits = bits >> 1 | new << 14;
            if short {
                bits = bits & !0x40 | new << 6;
            }
            bits
        };
        if synth.muted || self.envelope.volume == 0 {
            let after = time - self.timer;
            for _ in 0..=after / period {
                shift();
            }
            self.timer = period - after % period;
        } else {
            let levels = [level(self.envelope.volume), level(0)];
            let mut at = from + u64::from(self.timer);
            while at <= to {
                synth.set(3, at, levels[usize::from(shift() & 1)]);
                at += u64::from(period);
            }
            self.timer = (at - to) as u32;
        }
        self.bits = bits;
    }

    pub fn write(&mut self, register: u8, value: u8, between: bool) {
        match register {
            1 => self.length.set(value),
            2 => {
                self.envelope.write(value, self.enabled);
                self.enabled &= self.envelope.converter_on();
            }
            3 => self.control = value,
            4 => {
                self.length.control(value, between, &mut self.enabled);
                if value & 0x80 != 0 {
                    self.enabled = self.envelope.converter_on();
                    self.envelope.start();
                    self.bits = FULL;
                    self.timer = self.period();
                }
            }
            _ => {}
        }
    }
}
