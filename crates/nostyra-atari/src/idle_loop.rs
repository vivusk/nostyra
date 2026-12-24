//! Skips loops that only wait for something.
//!
//! A loop that comes back to the same address with the same registers, wrote nothing and
//! read nothing that changes by itself will repeat exactly until something else happens.
//! Whole iterations are then skipped, so the result is the same as running them.

use nostyra_cpu_6502::Cpu;

#[derive(Default)]
pub struct IdleLoop {
    /// Registers when the loop's first instruction was last reached.
    cpu: Cpu,
    clock: i32,
    /// Whether the above are from the last iteration, or only `cpu.pc` is.
    recorded: bool,
    /// Something happened since that may end the loop.
    pub dirty: bool,
    /// The clock at which something that the iteration read will change by itself.
    pub changes_at: Option<i32>,
    /// Runs every loop, to compare.
    #[cfg(test)]
    pub off: bool,
}

impl IdleLoop {
    /// Something was read that will change at `clock`.
    #[inline(always)]
    pub fn read_until(&mut self, clock: i32) {
        self.changes_at = Some(self.changes_at.map_or(clock, |first| first.min(clock)));
    }

    /// The processor stood still for that long, wherever in the loop it was.
    pub fn halted(&mut self, clocks: i32) {
        self.clock += clocks;
    }

    /// A jump landed on `cpu.pc` from further down. Returns the clock.
    #[inline(always)]
    pub fn jumped_back(&mut self, cpu: Cpu, clock: i32, deadline: i32) -> i32 {
        #[cfg(test)]
        if self.off {
            return clock;
        }
        // Most loops do something: find that out before copying any registers.
        if self.dirty || self.cpu.pc != cpu.pc {
            self.dirty = false;
            self.recorded = false;
            self.changes_at = None;
            self.cpu.pc = cpu.pc;
            return clock;
        }
        if self.recorded && self.cpu == cpu {
            return self.skip(clock, deadline);
        }
        self.cpu = cpu;
        self.clock = clock;
        self.recorded = true;
        self.changes_at = None;
        clock
    }

    #[cold]
    fn skip(&mut self, clock: i32, deadline: i32) -> i32 {
        let period = clock - std::mem::replace(&mut self.clock, clock);
        let until = deadline.min(self.changes_at.take().unwrap_or(i32::MAX));
        let left = until - clock;
        if left <= period || period <= 0 {
            return clock;
        }
        let skipped = (left - 1) / period * period;
        self.clock += skipped;
        clock + skipped
    }
}
