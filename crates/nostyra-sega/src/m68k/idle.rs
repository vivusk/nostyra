//! Loops that only wait; the same idea as in `z80/idle.rs`.

use super::{M68k, M68kBus};

/// Longer jumps back are no waiting loops.
const LONGEST: u32 = 128;

/// The registers and flags a pass may change.
#[derive(Clone, Default, PartialEq)]
struct Snapshot {
    r: [u32; 16],
    flags: [u32; 5],
    other_sp: u32,
    mask: u8,
}

#[derive(Clone, Default)]
pub(super) struct IdleLoop {
    /// Where the loop starts, or 0.
    start: u32,
    snapshot: Snapshot,
    clock: i32,
}

impl IdleLoop {
    #[inline]
    pub(super) fn forget(&mut self) {
        self.start = 0;
    }
}

impl M68k {
    /// A jump from `from` to `self.time.pc`.
    #[inline]
    pub(super) fn jumped<BUS: M68kBus>(&mut self, bus: &mut BUS, from: u32) {
        if from.wrapping_sub(self.time.pc) <= LONGEST {
            self.pass_done(bus);
        }
    }

    fn pass_done<BUS: M68kBus>(&mut self, bus: &mut BUS) {
        let snapshot = Snapshot {
            r: self.r,
            flags: [self.n, self.z, self.v, self.c, self.x],
            other_sp: self.other_sp,
            mask: self.mask,
        };
        if self.idle.start == self.time.pc && crate::skipping() {
            if let Some(limit) = bus.stable_until() {
                if self.idle.snapshot == snapshot {
                    let length = (self.time.clock - self.idle.clock).max(1);
                    let left = self.time.until.min(limit) - self.time.clock;
                    // One pass less than would fit, so that all its reads are in time.
                    let passes = (left / length - 1).max(0);
                    self.time.clock += passes * length;
                }
            }
        }
        self.idle = IdleLoop {
            start: self.time.pc,
            snapshot,
            clock: self.time.clock,
        };
        bus.start_watch();
    }
}
