//! POKEY, the sound chip in a few 7800 cartridges: four channels, each a divider whose
//! output flips by itself or takes the bits of a shift register.

mod polys;

use crate::synth::{Source, Synth};
use polys::Polys;

/// Clocks of the two slow bases for the dividers.
const FAST_BASE: i64 = 28;
const SLOW_BASE: i64 = 114;
/// How far the level moves for each step of volume, at most 60 in all.
const STEP: i32 = 512;
/// Clocks of the picture chip per clock of this one.
const CLOCK: i64 = 4;

/// Bits of AUDC.
const VOLUME_ONLY: u8 = 0x10;
const PURE: u8 = 0x20;
const FOUR: u8 = 0x40;
const NOT_FIVE: u8 = 0x80;

/// Bits of AUDCTL.
mod control {
    pub const SLOW: u8 = 0x01;
    pub const FILTER_2: u8 = 0x02;
    pub const FILTER_1: u8 = 0x04;
    pub const JOIN_34: u8 = 0x08;
    pub const JOIN_12: u8 = 0x10;
    pub const FULL_3: u8 = 0x20;
    pub const FULL_1: u8 = 0x40;
    pub const SHORT: u8 = 0x80;
}

#[derive(Clone, Copy, Default)]
pub struct Voice {
    pub frequency: u8,
    pub control: u8,
    /// The clock at which the divider runs out.
    pub next: i64,
    pub output: bool,
    /// What a filter keeps of the output.
    pub kept: bool,
}

#[derive(Default)]
pub struct Pokey {
    pub voices: [Voice; 4],
    pub control: u8,
    /// Off while the lowest two bits are 0: that also holds the shift registers.
    pub serial: u8,
    /// Clocks since the start, up to which everything is done.
    pub clock: i64,
    /// When the frame began, in clocks of the picture chip.
    pub frame: i64,
    /// Clock at which the shift registers started.
    pub polys_since: i64,
    pub level: i32,
}

impl Pokey {
    fn is_on(&self) -> bool {
        self.serial & 3 != 0
    }

    fn polys(&self, clock: i64) -> Polys {
        Polys {
            clock: if self.is_on() {
                clock - self.polys_since
            } else {
                0
            },
            short: self.control & control::SHORT != 0,
        }
    }

    /// Clocks between two ends of a voice's divider. The upper one of two joined voices has
    /// both frequencies; the lower one runs along with it.
    fn period(&self, voice: usize) -> i64 {
        let base = if self.control & control::SLOW != 0 {
            SLOW_BASE
        } else {
            FAST_BASE
        };
        let (join, full) = if voice < 2 {
            (control::JOIN_12, control::FULL_1)
        } else {
            (control::JOIN_34, control::FULL_3)
        };
        let frequency = |voice: usize| i64::from(self.voices[voice].frequency);
        let full = self.control & full != 0;
        if self.control & join != 0 {
            let both = frequency(voice & 2) + 256 * frequency(voice | 1);
            if full {
                both + 7
            } else {
                (both + 1) * base
            }
        } else if full && voice.is_multiple_of(2) {
            frequency(voice) + 4
        } else {
            (frequency(voice) + 1) * base
        }
    }

    /// The first end of a divider after `clock`. The slow bases never stop.
    fn next_end(&self, voice: usize, clock: i64) -> i64 {
        let next = clock + self.period(voice);
        let base = if self.control & control::SLOW != 0 {
            SLOW_BASE
        } else {
            FAST_BASE
        };
        if self.period(voice) % base == 0 {
            next - clock.rem_euclid(base)
        } else {
            next
        }
    }

    /// A divider ran out.
    fn end(&mut self, index: usize, clock: i64) {
        let polys = self.polys(clock);
        let control = self.voices[index].control;
        if control & NOT_FIVE != 0 || polys.five() {
            let output = &mut self.voices[index].output;
            *output = if control & PURE != 0 {
                !*output
            } else if control & FOUR != 0 {
                polys.four()
            } else {
                polys.long()
            };
        }
        // Two of the voices can clock filters for the other two.
        if index >= 2 {
            self.voices[index - 2].kept = self.voices[index - 2].output;
        }
    }

    fn sum(&self) -> i32 {
        let filtered = [control::FILTER_1, control::FILTER_2, 0, 0];
        (self.voices.iter().zip(filtered))
            .map(|(voice, filter)| {
                let through = self.control & filter != 0 && voice.kept;
                let on = voice.control & VOLUME_ONLY != 0 || voice.output != through;
                i32::from(on) * i32::from(voice.control & 0xF)
            })
            .sum()
    }

    fn step(&mut self, clock: i64, synth: &mut Synth) {
        self.level = self.sum() * STEP;
        let clock = (clock * CLOCK - self.frame) as i32;
        synth.set(Source::Pokey, clock, self.level);
    }

    fn clock_at(&self, time: i32) -> i64 {
        (self.frame + i64::from(time)) / CLOCK
    }

    /// Lets the voices run up to `time` in the frame.
    pub fn run_to(&mut self, time: i32, synth: &mut Synth) {
        let end = self.clock_at(time);
        if end <= self.clock {
            return;
        }
        if self.is_on() {
            loop {
                let ends = self.voices.map(|voice| voice.next);
                let next = ends[0].min(ends[1]).min(ends[2]).min(ends[3]);
                if next > end {
                    break;
                }
                for (index, at) in ends.into_iter().enumerate() {
                    if at == next {
                        self.end(index, next);
                        self.voices[index].next = next + self.period(index);
                    }
                }
                self.step(next, synth);
            }
        }
        self.clock = end;
    }

    pub fn read(&self, register: u16, time: i32) -> u8 {
        match register & 0xF {
            0xA => self.polys(self.clock_at(time)).random(),
            // Nothing is connected to its other inputs.
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, register: u16, value: u8, time: i32, synth: &mut Synth) {
        self.run_to(time, synth);
        let register = register & 0xF;
        match register {
            0..=7 => {
                let voice = &mut self.voices[usize::from(register >> 1)];
                if register & 1 == 0 {
                    // The divider takes it when it runs out the next time.
                    voice.frequency = value;
                } else {
                    voice.control = value;
                }
            }
            8 => {
                if self.control != value {
                    self.control = value;
                    self.restart();
                }
            }
            9 => self.restart(),
            0xF => {
                let was_on = self.is_on();
                self.serial = value;
                if self.is_on() && !was_on {
                    self.polys_since = self.clock;
                    self.restart();
                }
            }
            _ => return,
        }
        self.step(self.clock, synth);
    }

    fn restart(&mut self) {
        for voice in 0..4 {
            self.voices[voice].next = self.next_end(voice, self.clock);
        }
    }

    pub fn finish_frame(&mut self, clocks: i32) {
        self.frame += i64::from(clocks);
    }

    /// Brings what a damaged state may hold into range.
    pub fn repair(&mut self) {
        self.frame = self.frame.clamp(0, 1 << 60);
        let clock = self.frame / CLOCK;
        self.clock = self.clock.clamp(clock - 0x1000, clock + 0x1000).max(0);
        self.polys_since = self.polys_since.clamp(0, self.clock);
        self.level = self.level.clamp(0, 60 * STEP);
        // While the chip is off its dividers stay behind, until it is switched on.
        if self.is_on() {
            for voice in &mut self.voices {
                voice.next = voice.next.clamp(self.clock, self.clock + 0x100_0000);
            }
        }
    }
}
