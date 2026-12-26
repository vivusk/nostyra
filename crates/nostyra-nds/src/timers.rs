//! The four timers of one processor, worked out from the time.

use nostyra_core_kit::state_fields;

use crate::interrupts::line;

const ENABLED: u16 = 0x80;
const INTERRUPT: u16 = 0x40;
const CASCADE: u16 = 4;
const NEVER: u64 = u64::MAX;

#[derive(Clone, Default, PartialEq, Debug)]
struct Timer {
    reload: u16,
    control: u16,
    /// The counter at `since`.
    count: u16,
    since: u64,
}

state_fields!(Timer: reload, control, count, since);

#[derive(Clone, PartialEq, Debug)]
pub struct Timers {
    timers: [Timer; 4],
    /// When one that matters overflows.
    pub due: u64,
}

state_fields!(Timers: timers, due);

impl Default for Timers {
    fn default() -> Self {
        Self {
            timers: Default::default(),
            due: NEVER,
        }
    }
}

impl Timer {
    fn runs(&self) -> bool {
        self.control & ENABLED != 0
    }

    /// Bits to shift from 67 MHz to steps.
    fn scale(&self) -> u32 {
        1 + [0, 6, 8, 10][usize::from(self.control & 3)]
    }

    /// Moves `count` and `since` to the last step before `now`. Gives the number of
    /// overflows.
    fn catch_up(&mut self, now: u64) -> u64 {
        let steps = now.saturating_sub(self.since) >> self.scale();
        self.since += steps << self.scale();
        self.step(steps)
    }

    fn step(&mut self, steps: u64) -> u64 {
        let first = 0x1_0000 - u64::from(self.count);
        if steps < first {
            self.count += steps as u16;
            return 0;
        }
        let round = 0x1_0000 - u64::from(self.reload);
        let rest = steps - first;
        self.count = self.reload + (rest % round) as u16;
        1 + rest / round
    }

    fn overflows_at(&self) -> u64 {
        self.since + ((0x1_0000 - u64::from(self.count)) << self.scale())
    }
}

impl Timers {
    fn cascades(&self, index: usize) -> bool {
        index != 0 && self.timers[index].control & CASCADE != 0
    }

    /// Brings all timers up to `now`. Gives the interrupts of those that overflowed.
    pub fn overflow(&mut self, now: u64) -> u32 {
        let mut interrupts = 0;
        let mut below = 0;
        for i in 0..4 {
            let cascades = self.cascades(i);
            let timer = &mut self.timers[i];
            if !timer.runs() {
                below = 0;
                continue;
            }
            below = if cascades {
                timer.step(below)
            } else {
                timer.catch_up(now)
            };
            if below != 0 && timer.control & INTERRUPT != 0 {
                interrupts |= line::TIMER << i;
            }
        }
        self.plan();
        interrupts
    }

    /// Overflows matter if they make an interrupt or drive the next timer.
    fn plan(&mut self) {
        self.due = NEVER;
        for i in 0..4 {
            let drives = i < 3 && self.cascades(i + 1) && self.timers[i + 1].runs();
            let timer = &self.timers[i];
            if timer.runs() && !self.cascades(i) && (drives || timer.control & INTERRUPT != 0) {
                self.due = self.due.min(timer.overflows_at());
            }
        }
    }

    pub fn read(&self, index: usize, now: u64) -> u32 {
        let mut timer = self.timers[index].clone();
        if timer.runs() && !self.cascades(index) {
            timer.catch_up(now);
        }
        u32::from(timer.count) | u32::from(timer.control) << 16
    }

    /// Writes reload (lower half) and control. Call `overflow` before.
    pub fn write(&mut self, index: usize, value: u32, mask: u32, now: u64) {
        let was_driven = self.cascades(index);
        let timer = &mut self.timers[index];
        let old = u32::from(timer.reload) | u32::from(timer.control) << 16;
        let new = old & !mask | value & mask;
        let was_running = timer.runs();
        timer.reload = new as u16;
        timer.control = (new >> 16) as u16 & 0xC7;
        if timer.runs() && !was_running {
            timer.count = timer.reload;
        }
        if timer.runs() && (was_driven || !was_running) {
            timer.since = now;
        }
        self.plan();
    }

    /// Brings values of a damaged state back into reach.
    pub fn repair(&mut self, latest: u64) {
        for timer in &mut self.timers {
            // One that stands still may have done so for ever.
            timer.since = timer.since.min(latest);
        }
        self.plan();
    }
}
