//! Noise from a shift register of 15 or 7 bits.

use nostyra_core_kit::state_fields;

use super::envelope::{Envelope, Length};
use super::synth::Synth;

const FULL: u16 = 0x7FFF;
/// The longest period, in clocks: divider 7 with the largest shift.
const LONGEST: u32 = (16 * 7) << 15;
/// Steps that can be taken at once in either length.
const BATCH: u32 = 6;

/// The register after up to `BATCH` steps. Each step moves all bits down and puts the
/// difference of the two lowest in at the top; for short noise also into bit 6.
pub fn shifted(bits: u16, steps: u32, short: bool) -> u16 {
    let new = (bits ^ bits >> 1) & ((1 << steps) - 1);
    let moved = bits >> steps | new << (15 - steps);
    if short {
        moved & !0x7F | (bits & 0x7F) >> steps | new << (7 - steps)
    } else {
        moved
    }
}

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
        self.timer = self.timer.min(LONGEST);
    }

    /// For states from damaged files.
    pub fn repair(&mut self) {
        self.envelope.repair();
        self.bits &= FULL;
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

    pub fn output(&self, synth: &Synth) -> i32 {
        if self.envelope.converter_on() {
            synth.level(self.digital())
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
        if synth.is_silent(3) || self.envelope.volume == 0 {
            let after = time - self.timer;
            let mut steps = 1 + after / period;
            while steps > 0 {
                let few = steps.min(BATCH);
                self.bits = shifted(self.bits, few, short);
                steps -= few;
            }
            self.timer = period - after % period;
            return;
        }
        let levels = [self.envelope.volume, 0].map(|volume| synth.level(volume));
        let mut at = from + u64::from(self.timer);
        while at <= to {
            let few = (((to - at) / u64::from(period)) as u32 + 1).min(BATCH);
            // Bit 0 is what comes out, so the next steps are already in the register. Only
            // where it changes there is something to do.
            let mut changes = (self.bits ^ self.bits >> 1) & ((1 << few) - 1);
            while changes != 0 {
                let step = changes.trailing_zeros();
                let new = self.bits >> (step + 1) & 1;
                synth.set(3, at + u64::from(step * period), levels[usize::from(new)]);
                changes &= changes - 1;
            }
            self.bits = shifted(self.bits, few, short);
            at += u64::from(few * period);
        }
        self.timer = (at - to) as u32;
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
