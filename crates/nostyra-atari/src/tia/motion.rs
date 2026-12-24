//! HMOVE: extra clocks for the objects while the beam is off.
//!
//! A counter runs through 16 steps, one every four colour clocks. An object gets a clock with
//! each step until the counter meets its motion register. If the register changes so that
//! they never meet, the clocks go on, line after line; some games draw stars that way.

use super::line_bits::{LineBits, WIDTH};
use super::object::Object;
use super::BLANK;

/// Steps are at colour clocks 1, 5, 9 ... of a line.
const STEP: i32 = 4;
const PHASE: i32 = 1;
const STEPS: u8 = 16;

#[derive(Clone, Copy)]
pub struct Motion {
    /// The motion registers as numbers of clocks: 0 is furthest to the right.
    pub clocks: [u8; 5],
    /// Bit per object: still gets clocks.
    pub moving: u8,
    /// The next step, `STEPS` when over.
    pub step: u8,
    /// HMOVE was strobed before the picture of this line began.
    pub strobed: bool,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            clocks: [8; 5],
            moving: 0,
            step: STEPS,
            strobed: false,
        }
    }
}

impl Motion {
    #[inline(always)]
    pub fn is_busy(&self) -> bool {
        self.moving != 0 || self.step < STEPS
    }

    pub fn start(&mut self) {
        self.moving = 0x1F;
        self.step = 0;
    }

    /// Steps in the clocks after `from`, up to and including `to`. Where the beam is on, the
    /// objects have their usual clock, and an extra one does not move them.
    pub fn run(&mut self, from: i32, to: i32, blank_end: i32, objects: &mut [Object; 5]) {
        let count = |at: i32| (at + STEP - PHASE) / STEP;
        let steps = |from: i32, to: i32| (count(to) - count(from)).max(0) as u32;
        let hidden = steps(from, to.min(blank_end));
        if hidden > 0 {
            let given = self.advance(hidden);
            for (object, given) in objects.iter_mut().zip(given) {
                if given > 0 {
                    object.clock(given);
                }
            }
        }
        let shown = steps(from, to) - hidden;
        if shown > 0 {
            let first = count(from.max(blank_end)) * STEP + PHASE - BLANK;
            for (object, given) in objects.iter_mut().zip(self.advance(shown)) {
                if given > 0 {
                    let from = (first + 1 - STEP).max(0) as u32;
                    let to = (first + STEP * given as i32).min(WIDTH as i32) as u32;
                    object.disturbed = object.disturbed.or(LineBits::range(from, to));
                }
            }
        }
    }

    /// Goes on by some steps, and returns how many clocks each object gets.
    fn advance(&mut self, steps: u32) -> [u32; 5] {
        let mut given = [0; 5];
        for (i, given) in given.iter_mut().enumerate() {
            if self.moving >> i & 1 == 0 {
                continue;
            }
            *given = steps;
            // Once through, the counter stands at 0 again.
            let meets = match self.clocks[i] {
                0 if self.step > 0 => STEPS,
                clocks => clocks,
            };
            if self.step <= meets && u32::from(meets - self.step) < steps {
                *given = u32::from(meets - self.step);
                self.moving &= !(1 << i);
            }
        }
        self.step = u32::from(self.step).saturating_add(steps).min(STEPS.into()) as u8;
        given
    }
}
