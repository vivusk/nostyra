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
    /// Called when a jump lands on `pc` from further down. Returns whether the last iteration
    /// of the loop there did anything; if not, `did_nothing` has to be called.
    #[inline(always)]
    pub(crate) fn loop_works(&mut self, pc: u16) -> bool {
        let idle = &mut self.idle;
        let works = idle.dirty || idle.cpu.pc != pc;
        if works {
            idle.dirty = false;
            idle.recorded = false;
            idle.cpu.pc = pc;
        }
        works
    }

    /// The last iteration did not change anything outside the registers. Returns the clock.
    #[inline(never)]
    pub(crate) fn did_nothing(&mut self, cpu: Cpu, clock: i64) -> i64 {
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
