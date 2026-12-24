//! TIA in the 7800: only its sound and its input pins are used.
//!
//! It counts lines of its own, a little longer than those of the picture.

use crate::synth::Synth;
use crate::tia::audio::{self, Channel, POINTS};
use crate::tia::LINE;

/// The chip's clocks are twice as long as those of the picture chip.
const CLOCK: i32 = 2;
/// The chip's share of the sound: the rest is for the one in the cartridge.
const SHARE: f64 = 0.7;
/// The most that both channels can add up to.
const LOUDEST: usize = 30;

pub struct TiaSound {
    pub channels: [Channel; 2],
    /// When this line of the chip's began, and which of its points comes next.
    pub line_start: i32,
    pub point: u8,
    pub level: i32,
    levels: [i32; LOUDEST + 1],
}

impl Default for TiaSound {
    fn default() -> Self {
        Self {
            channels: Default::default(),
            line_start: 0,
            point: 0,
            level: 0,
            levels: std::array::from_fn(|volume| (f64::from(audio::level(volume)) * SHARE) as i32),
        }
    }
}

impl TiaSound {
    /// Lets the channels run up to a clock of the picture chip.
    pub fn run_to(&mut self, time: i32, synth: &mut Synth) {
        loop {
            let at = self.line_start + POINTS[usize::from(self.point)] * CLOCK;
            if at > time {
                return;
            }
            match self.point % 3 {
                0 => self.channels.iter_mut().for_each(Channel::settle),
                1 => {
                    let volume = self.channels[0].output() + self.channels[1].output();
                    let level = self.levels[volume];
                    synth.step(at, level - self.level);
                    self.level = level;
                }
                _ => self.channels.iter_mut().for_each(Channel::clock),
            }
            self.point += 1;
            if usize::from(self.point) == POINTS.len() {
                self.point = 0;
                self.line_start += LINE * CLOCK;
            }
        }
    }

    pub fn write(&mut self, register: usize, value: u8, time: i32, synth: &mut Synth) {
        self.run_to(time, synth);
        self.channels[register & 1].write(register >> 1, value);
    }

    pub fn finish_frame(&mut self, clocks: i32) {
        self.line_start -= clocks;
    }

    /// After loading a state: the level is what it was, so nothing clicks.
    pub fn repair(&mut self) {
        self.point %= POINTS.len() as u8;
        self.line_start = self.line_start.clamp(-LINE * CLOCK, LINE * CLOCK);
        self.channels.iter_mut().for_each(Channel::repair);
        self.level = self.level.clamp(0, self.levels[LOUDEST]);
    }
}
