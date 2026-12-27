//! The main processor's four timers. They are counted when somebody looks.

use crate::console::{Console, Event};
use crate::hardware::irq;
use crate::screen::{Timing, NTSC};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Timer {
    pub mode: u32,
    pub compare: u32,
    pub hold: u32,
    /// The count at `since`, a time in cycles.
    count: u32,
    since: u64,
    /// Cycles for a line of the picture.
    line: u64,
}

kept!(Timer {
    mode,
    compare,
    hold,
    count,
    since,
    line
});

impl Default for Timer {
    fn default() -> Self {
        Self {
            mode: 0,
            compare: 0,
            hold: 0,
            count: 0,
            since: 0,
            line: NTSC.line,
        }
    }
}

impl Timer {
    pub fn is_possible(&self, latest: u64) -> bool {
        let known = Timing::all().iter().any(|timing| timing.line == self.line);
        known && self.count <= 0xFFFF && self.since <= latest
    }
}

const CLEARS: u32 = 1 << 6;
const RUNS: u32 = 1 << 7;
const ON_COMPARE: u32 = 1 << 8;
const ON_OVERFLOW: u32 = 1 << 9;
const COMPARED: u32 = 1 << 10;
const OVERFLOWED: u32 = 1 << 11;

impl Timer {
    /// Cycles of the processor for one step.
    fn pace(&self) -> u64 {
        [2, 32, 512, self.line][self.mode as usize & 3]
    }

    /// Brings the count up to a time, and sets the flags for what happened meanwhile.
    fn advance(&mut self, now: u64) {
        if self.mode & RUNS == 0 {
            self.since = now;
            return;
        }
        let pace = self.pace();
        let mut steps = now.saturating_sub(self.since) / pace;
        self.since += steps * pace;
        while steps > 0 {
            let to_compare = if self.count < self.compare {
                self.compare - self.count
            } else {
                u32::MAX
            };
            let to_overflow = 0x1_0000 - self.count;
            let next = u64::from(to_compare.min(to_overflow));
            if steps < next {
                self.count += steps as u32;
                return;
            }
            steps -= next;
            self.count += next as u32;
            if next == u64::from(to_compare) {
                self.mode |= COMPARED;
                if self.mode & CLEARS != 0 {
                    self.count = 0;
                    if self.compare == 0 {
                        return;
                    }
                }
            }
            if self.count >= 0x1_0000 {
                self.count = 0;
                self.mode |= OVERFLOWED;
            }
        }
    }

    /// When the next interrupt is due.
    fn next(&self) -> u64 {
        if self.mode & RUNS == 0 {
            return u64::MAX;
        }
        let mut steps = u64::MAX;
        if self.mode & ON_COMPARE != 0 && self.mode & COMPARED == 0 {
            let compare = u64::from(self.compare);
            let count = u64::from(self.count);
            steps = if count < compare {
                compare - count
            } else {
                0x1_0000 - count + compare.max(1)
            };
        }
        if self.mode & ON_OVERFLOW != 0 && self.mode & OVERFLOWED == 0 {
            steps = steps.min(0x1_0000 - u64::from(self.count));
        }
        if steps == u64::MAX {
            return u64::MAX;
        }
        self.since + steps * self.pace()
    }
}

impl Console {
    /// Drives the television in another way. What was counted until now stays.
    pub fn set_timing(&mut self, timing: Timing) {
        self.timing = timing;
        let now = self.now();
        for number in 0..self.timers.len() {
            let timer = &mut self.timers[number];
            timer.advance(now);
            timer.line = timing.line;
            let next = timer.next();
            self.plan(Event::Timer0 as usize + number, next);
        }
        self.side.set_line(timing.line);
    }

    pub fn read_timer(&mut self, at: u32) -> u32 {
        let now = self.now();
        self.holds_until = now;
        let timer = &mut self.timers[at as usize >> 11 & 3];
        timer.advance(now);
        match at & 0x7F0 {
            0x00 => timer.count,
            0x10 => timer.mode,
            0x20 => timer.compare,
            0x30 => timer.hold,
            _ => 0,
        }
    }

    pub fn write_timer(&mut self, at: u32, value: u32) {
        let now = self.now();
        let number = at as usize >> 11 & 3;
        let timer = &mut self.timers[number];
        timer.advance(now);
        match at & 0x7F0 {
            0x00 => {
                timer.count = value & 0xFFFF;
                timer.since = now;
            }
            0x10 => {
                let flags = timer.mode & (COMPARED | OVERFLOWED) & !value;
                timer.mode = value & 0x3FF | flags;
                timer.since = now;
            }
            0x20 => timer.compare = value & 0xFFFF,
            0x30 => timer.hold = value & 0xFFFF,
            _ => {}
        }
        let next = timer.next();
        self.plan(Event::Timer0 as usize + number, next);
    }

    /// The time has come for a timer's interrupt.
    pub fn timer_due(&mut self, number: usize) {
        let now = self.now();
        let timer = &mut self.timers[number];
        let before = timer.mode;
        timer.advance(now);
        let raised = timer.mode & !before;
        let asks = raised & COMPARED != 0 && before & ON_COMPARE != 0
            || raised & OVERFLOWED != 0 && before & ON_OVERFLOW != 0;
        let next = timer.next();
        self.plan(Event::Timer0 as usize + number, next);
        if asks {
            self.interrupt(irq::TIMER0 + number as u32);
        }
    }
}
