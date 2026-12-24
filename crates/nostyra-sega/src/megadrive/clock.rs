//! The 68000's clock and the console's.
//!
//! Every 128 cycles the processor loses two while memory is refreshed. It does not know:
//! its own clock leaves them out, and this converts between the two.

use nostyra_core_kit::state_fields;

use crate::m68k::{Time, CYCLE};

const PERIOD: i32 = 128 * CYCLE;
const REFRESH: i32 = 2 * CYCLE;

#[derive(Clone, Copy, Default)]
pub struct RefreshClock {
    /// Added to the processor's clock this counts from the last refresh before the start
    /// of the frame.
    phase: i32,
}

state_fields!(RefreshClock: phase);

impl RefreshClock {
    /// The console's clock when the processor's shows `clock`.
    #[inline]
    pub fn now(self, clock: i32) -> i32 {
        clock + (clock + self.phase).div_euclid(PERIOD) * REFRESH
    }

    /// What the processor's clock shows at the latest when the console's shows `now`.
    pub fn processor(self, now: i32) -> i32 {
        let time = now.saturating_add(self.phase);
        let whole = time.div_euclid(PERIOD + REFRESH);
        whole * PERIOD + time.rem_euclid(PERIOD + REFRESH).min(PERIOD) - self.phase
    }

    /// The processor stands still until the console's clock shows `now`.
    pub fn wait_until(&mut self, time: &mut Time, now: i32) {
        let missing = now - self.now(time.clock);
        if missing > 0 {
            let clocks = (missing + CYCLE - 1) / CYCLE * CYCLE;
            time.clock += clocks;
            self.phase -= clocks;
        }
    }

    /// Moves the zero point of both clocks; returns the processor's new clock.
    pub fn rebase(&mut self, clock: i32, clocks: i32) -> i32 {
        let new = self.now(clock) - clocks;
        self.phase = (clock + self.phase).rem_euclid(PERIOD) - new;
        new
    }

    /// Repairs values from a damaged state.
    pub fn limit(&mut self, clock: i32) {
        self.phase = (clock.wrapping_add(self.phase)).rem_euclid(PERIOD) - clock;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converting_there_and_back_gives_the_same() {
        let clock = RefreshClock { phase: 333 };
        for processor in (0..20_000).step_by(7) {
            let now = clock.now(processor);
            assert_eq!(clock.processor(now), processor);
        }
        let mut moved = clock;
        let start = moved.rebase(9100, 9000);
        assert_eq!(moved.now(start), clock.now(9100) - 9000);
        assert_eq!(moved.now(start + 7000), clock.now(16_100) - 9000);
    }
}
