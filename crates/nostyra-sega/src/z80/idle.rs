//! Loops that only wait.
//!
//! If the registers are the same as when the loop was entered the last time, nothing was
//! written and nothing read can have changed, then the next pass will do the same again.
//! Whole passes are skipped up to the moment something can change, so the result is that of
//! running them.

use super::{Z80Bus, Z80};

/// Longer jumps back are no waiting loops.
const LONGEST: u16 = 64;

/// The registers a pass may change, packed for a quick comparison.
type Snapshot = (u64, [u16; 3]);

#[derive(Clone, Default)]
pub(super) struct IdleLoop {
    /// Where the loop starts; `None` if none is watched.
    start: Option<u16>,
    registers: Snapshot,
    clock: i32,
    refresh: u8,
}

impl IdleLoop {
    #[inline]
    pub(super) fn forget(&mut self) {
        self.start = None;
    }
}

impl Z80 {
    fn snapshot(&self) -> Snapshot {
        (
            u64::from_le_bytes(self.r),
            [self.sp, self.index[0], self.index[1]],
        )
    }

    /// A jump back to `self.pc` from `from`.
    #[inline]
    pub(super) fn jumped<BUS: Z80Bus>(&mut self, bus: &mut BUS, from: u16) {
        if from.wrapping_sub(self.pc) <= LONGEST {
            self.pass_done(bus);
        }
    }

    fn pass_done<BUS: Z80Bus>(&mut self, bus: &mut BUS) {
        let registers = self.snapshot();
        if self.idle.start == Some(self.pc) && self.idle.registers == registers {
            if let Some(limit) = bus.stable_until() {
                let length = self.clock - self.idle.clock;
                let left = self.until.min(limit) - self.clock;
                // One pass less than would fit: the reads of the last one must be in time.
                let passes = left / length.max(1) - 1;
                if passes > 0 {
                    self.clock += passes * length;
                    let refreshes = self.refresh.wrapping_sub(self.idle.refresh);
                    self.refresh = self
                        .refresh
                        .wrapping_add(refreshes.wrapping_mul(passes as u8));
                }
            }
        }
        self.idle = IdleLoop {
            start: Some(self.pc),
            registers,
            clock: self.clock,
            refresh: self.refresh,
        };
        bus.start_watch();
    }

    /// `DJNZ $` is a delay: passes of 13 cycles, of which the last takes 8. Does as many as
    /// there is time for and returns what is left in B after one more.
    #[inline]
    pub(super) fn delay(&mut self, count: u8) -> u8 {
        let more = i32::from(count.wrapping_sub(1));
        let passes = ((self.until - self.clock) / 13).clamp(0, more);
        self.clock += passes * 13;
        self.refresh = self.refresh.wrapping_add(passes as u8);
        (more - passes) as u8
    }
}
