//! Fast-forwards loops that only wait for an interrupt.
//!
//! A loop that comes back to the same address with the same registers, wrote nothing and
//! read nothing that changes by itself will repeat exactly until the next event. Whole
//! iterations are then skipped, so the result is identical to running them.

use crate::cpu_registers::CpuRegisters;
use crate::processor::{Bus, Processor};

#[derive(Default)]
pub struct IdleLoop {
    /// Registers when the loop head was last reached.
    snapshot: CpuRegisters,
    clock: i32,
    /// Something happened since the snapshot that may end the loop.
    pub dirty: bool,
    /// Clock at which a value read since the snapshot changes on its own.
    pub limit: Option<i32>,
}

impl IdleLoop {
    /// Time passed, or its origin moved, without the loop noticing: keep the measured
    /// period right.
    #[inline(always)]
    pub fn shift_clock(&mut self, clocks: i32) {
        self.clock += clocks;
        // Blanking flags were read against the old position.
        self.dirty |= self.limit.is_some();
    }
}

impl<B: Bus> Processor<B> {
    /// Called when a backward jump lands on `cpu.pc`.
    #[inline(always)]
    pub(crate) fn skip_idle_loop(&mut self) {
        if !self.idle.dirty && self.idle.snapshot == self.cpu {
            self.skip_iterations();
        }
        // Copying the registers on every loop is only worth it for short waits, but
        // telling those apart costs as much as the copy.
        self.idle.snapshot = self.cpu.clone();
        self.idle.clock = self.clock;
        self.idle.dirty = false;
        self.idle.limit = None;
    }

    #[cold]
    fn skip_iterations(&mut self) {
        let limit = self
            .idle
            .limit
            .map_or(self.next_event, |at| at.min(self.next_event));
        let period = self.clock - self.idle.clock;
        let left = limit.saturating_sub(self.clock);
        if period > 0 && left > 0 {
            self.clock += left / period * period;
        }
    }
}
