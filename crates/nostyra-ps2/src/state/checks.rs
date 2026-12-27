//! What has to be true of a machine that comes out of a file. Everything else may be
//! wrong as well, but then the program goes wrong and not the core.

use crate::bus::MEMORY_BYTES;
use crate::console::Console;
use crate::screen::Timing;
use crate::side::RATIO;

/// Cycles by which things that belong together may lie apart: some fields.
const NEAR: u64 = 1 << 26;
/// Hundreds of years; sums with it do not overflow.
const LATEST: u64 = 1 << 60;

/// From here on are the events that nobody waits for.
const NEVER: u64 = u64::MAX - RATIO;

impl Console {
    pub(super) fn is_possible(&self) -> bool {
        self.memory.len() == MEMORY_BYTES
            && self.has_possible_times()
            && self.cpu.gpr[0].0 == [0; 2]
            && self.vu0.is_possible(4 << 10)
            && self.vu1.is_possible(16 << 10)
            && self.vifs.iter().all(|vif| vif.is_possible())
            && self.third_at <= self.third.len()
            && self.gs.is_possible()
            && self.ipu.is_possible()
            && self.kernel.is_possible()
            && self.side.is_possible()
    }

    fn has_possible_times(&self) -> bool {
        let slice = u64::from(self.cpu.slice.unsigned_abs());
        if self.deadline > LATEST || slice > self.deadline.min(NEAR) {
            return false;
        }
        let now = self.now();
        let is_near = |time: u64| time.abs_diff(now) <= NEAR;
        let known = |timing: &Timing| Timing::all().contains(timing);
        self.fields <= LATEST
            && self.events.iter().all(|at| *at <= LATEST || *at >= NEVER)
            && is_near(self.next_field)
            && is_near(self.side.time().saturating_mul(RATIO))
            && [self.vu1_free_at, self.vu1_begun_at]
                .iter()
                .all(|at| *at <= now + NEAR)
            && known(&self.timing)
            && self
                .timers
                .iter()
                .all(|timer| timer.is_possible(now + NEAR))
    }
}
