//! Skips loops that only wait for something.
//!
//! A loop that comes back to the same address with the same registers, changed nothing and
//! read nothing that changes by itself will repeat exactly until the next event. Whole
//! iterations are then skipped, so the result is the same as running them.

use crate::bus::Bus;
use crate::cpu::Cpu;
use crate::timers::NEVER;

pub struct IdleLoop {
    /// Registers when the loop's first instruction was last reached, and when that was.
    cpu: Cpu,
    clock: i64,
    /// Whether the above are from the last iteration, or only `cpu.pc` is.
    recorded: bool,
    /// Something happened since that may end the loop.
    pub dirty: bool,
    /// What the iteration read stays the same until then.
    pub until: i64,
    /// Never skip anything, to have something to compare with.
    #[cfg(test)]
    pub off: bool,
}

impl Default for IdleLoop {
    fn default() -> Self {
        Self {
            cpu: Cpu::default(),
            clock: 0,
            recorded: false,
            dirty: true,
            until: NEVER,
            #[cfg(test)]
            off: false,
        }
    }
}

impl Bus {
    /// Called when a jump lands on `cpu.pc` from further down. Returns the clock.
    #[inline(always)]
    pub(crate) fn jumped_back(&mut self, cpu: Cpu, clock: i64) -> i64 {
        let idle = &mut self.idle;
        // Most loops do something: find that out before copying any registers.
        if idle.dirty || idle.cpu.pc != cpu.pc {
            idle.dirty = false;
            idle.recorded = false;
            idle.cpu.pc = cpu.pc;
            return clock;
        }
        self.did_nothing(cpu, clock)
    }

    /// The last iteration of the loop did not change anything outside the registers.
    #[inline(never)]
    fn did_nothing(&mut self, cpu: Cpu, clock: i64) -> i64 {
        let idle = &mut self.idle;
        if idle.recorded && idle.cpu == cpu {
            return self.skip_iterations(clock);
        }
        idle.cpu = cpu;
        idle.clock = clock;
        idle.recorded = true;
        idle.until = NEVER;
        clock
    }

    #[cold]
    fn skip_iterations(&mut self, clock: i64) -> i64 {
        // Accesses to the timers wait for the next round of 16 ticks. An iteration that has
        // one takes whole rounds itself, so skipping does not change how long they wait.
        let period = clock - std::mem::replace(&mut self.idle.clock, clock);
        let until = std::mem::replace(&mut self.idle.until, NEVER);
        #[cfg(test)]
        if self.idle.off {
            return clock;
        }
        let left = until.min(self.deadline) - clock;
        if left <= period || period <= 0 {
            return clock;
        }
        let skipped = (left - 1) / period * period;
        self.idle.clock += skipped;
        clock + skipped
    }
}
