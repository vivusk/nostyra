//! Skips loops that only wait for something.
//!
//! A loop that comes back to the same address with the same registers, wrote nothing and
//! read nothing that changes by itself will repeat exactly until the next event. Whole
//! iterations are then skipped, so the result is the same as running them.

use nostyra_cpu_6502::Cpu;

use crate::console::Bus;

#[derive(Default)]
pub struct IdleLoop {
    /// Registers when the loop's first instruction was last reached.
    cpu: Cpu,
    clock: i32,
    /// Whether the above are from the last iteration, or only `cpu.pc` is.
    recorded: bool,
    /// Something happened since that may end the loop.
    pub dirty: bool,
    /// The dot at which the iteration first read the PPU's status, which changes at times
    /// that can be foretold.
    pub status_read: Option<i32>,
}

impl Bus {
    /// Called when a jump lands on `cpu.pc` from further down. Returns the clock.
    #[inline(always)]
    pub(crate) fn skip_idle_loop(&mut self, cpu: Cpu, clock: i32) -> i32 {
        let idle = &mut self.idle;
        // Most loops do something: find that out before copying any registers.
        if idle.dirty || idle.cpu.pc != cpu.pc {
            idle.dirty = false;
            idle.recorded = false;
            idle.status_read = None;
            idle.cpu.pc = cpu.pc;
            return clock;
        }
        if idle.recorded && idle.cpu == cpu {
            return self.skip_iterations(clock);
        }
        idle.cpu = cpu;
        idle.clock = clock;
        idle.recorded = true;
        idle.status_read = None;
        clock
    }

    #[cold]
    fn skip_iterations(&mut self, clock: i32) -> i32 {
        let period = clock - std::mem::replace(&mut self.idle.clock, clock);
        let mut until = self.next_event;
        if let Some(read) = self.idle.status_read.take() {
            let change = self.ppu.status_changes_after(read);
            until = until.min(self.clocks.clock(change));
        }
        let left = until - clock;
        if left <= period || period <= 0 {
            return clock;
        }
        let skipped = (left - 1) / period * period;
        self.idle.clock += skipped;
        clock + skipped
    }
}
