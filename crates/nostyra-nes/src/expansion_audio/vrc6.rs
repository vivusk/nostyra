//! Konami VRC6: two pulses and a sawtooth.

use nostyra_core_kit::state_fields;

use super::{repair_voice, Chip};
use crate::boards::swap_lines;

/// One step of its 6 bit output; a pulse is as loud as one of the console's.
const VOLUME: i32 = 238;

#[derive(Default)]
struct Voice {
    /// Pulse: duty and volume. Sawtooth: what is added at each step.
    control: u8,
    period: u16,
    on: bool,
    step: u8,
    sum: u8,
    next: i32,
}

state_fields!(Voice: control, period, on, step, sum, next);

#[derive(Default)]
pub struct Vrc6Sound {
    voices: [Voice; 3],
    speed: u8,
    swapped: bool,
}

state_fields!(Vrc6Sound: voices, speed);

const SAWTOOTH: usize = 2;

impl Vrc6Sound {
    pub fn new(swapped: bool) -> Self {
        Self {
            swapped,
            ..Default::default()
        }
    }
}

impl Voice {
    fn output(&self, sawtooth: bool) -> i32 {
        let level = match () {
            () if !self.on => 0,
            () if sawtooth => self.sum >> 3,
            () if self.control & 0x80 != 0 || self.step <= self.control >> 4 & 7 => {
                self.control & 0xF
            }
            () => 0,
        };
        level.into()
    }
}

impl Chip for Vrc6Sound {
    fn write(&mut self, address: u16, value: u8, clock: i32) {
        let address = if self.swapped {
            swap_lines(address)
        } else {
            address
        };
        if address & 0xF003 == 0x9003 {
            self.speed = value;
        }
        let voice = match address & 0xF000 {
            0x9000 => &mut self.voices[0],
            0xA000 => &mut self.voices[1],
            0xB000 => &mut self.voices[SAWTOOTH],
            _ => return,
        };
        match address & 3 {
            0 => voice.control = value,
            1 => voice.period = voice.period & 0xF00 | u16::from(value),
            2 => {
                voice.period = voice.period & 0xFF | u16::from(value & 0xF) << 8;
                let on = value & 0x80 != 0;
                if on && !voice.on {
                    voice.next = clock + i32::from(voice.period) + 1;
                }
                if !on {
                    (voice.step, voice.sum) = (0, 0);
                }
                voice.on = on;
            }
            _ => {}
        }
    }

    fn next(&self) -> i32 {
        if self.speed & 1 != 0 {
            return i32::MAX;
        }
        let next = |voice: &Voice| if voice.on { voice.next } else { i32::MAX };
        self.voices.iter().map(next).min().unwrap_or(i32::MAX)
    }

    fn step(&mut self) {
        let at = self.next();
        let faster = match self.speed {
            speed if speed & 4 != 0 => 8,
            speed if speed & 2 != 0 => 4,
            _ => 0,
        };
        for (number, voice) in self.voices.iter_mut().enumerate() {
            if !voice.on || voice.next != at {
                continue;
            }
            voice.next += i32::from(voice.period >> faster) + 1;
            if number < SAWTOOTH {
                voice.step = (voice.step + 1) & 0xF;
                continue;
            }
            // Every other of 14 steps adds; the last one clears.
            voice.step += 1;
            if voice.step >= 14 {
                (voice.step, voice.sum) = (0, 0);
            } else if voice.step & 1 == 0 {
                voice.sum = voice.sum.wrapping_add(voice.control & 0x3F);
            }
        }
    }

    fn level(&self) -> i32 {
        let [first, second, sawtooth] = &self.voices;
        (first.output(false) + second.output(false) + sawtooth.output(true)) * VOLUME
    }

    fn finish_frame(&mut self, cycles: i32) {
        for voice in &mut self.voices {
            // Stopped voices would run out of range.
            voice.next = (voice.next - cycles).max(-cycles);
        }
    }

    fn repair(&mut self, clock: i32) {
        for voice in &mut self.voices {
            repair_voice(&mut voice.next, clock);
            voice.step &= 0xF;
        }
    }
}
