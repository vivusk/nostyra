//! TIA in the 7800: only its sound and its input pins are used.
//!
//! It counts lines of its own, a little longer than those of the picture.

use crate::synth::Synth;
use crate::tia::audio::{Channel, POINTS};
use crate::tia::LINE;

/// The chip's clocks are twice as long as those of the picture chip.
const CLOCK: i32 = 2;
/// How far the level moves for each step of volume, at most 30 in all.
const STEP: i32 = 420;

#[derive(Default)]
pub struct TiaSound {
    pub channels: [Channel; 2],
    /// When this line of the chip's began, and which of its points comes next.
    pub line_start: i32,
    pub point: u8,
    pub level: i32,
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
                    let level = volume as i32 * STEP;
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
        self.level = self.level.clamp(0, 30 * STEP);
    }
}
