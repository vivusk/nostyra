//! The six timers of the other computer.

use super::{Due, Side, RATIO};
use crate::screen::{Timing, NTSC};

mod mode {
    pub const RESET: u32 = 1 << 3;
    pub const ON_TARGET: u32 = 1 << 4;
    pub const ON_OVERFLOW: u32 = 1 << 5;
    pub const REPEATS: u32 = 1 << 6;
    pub const OUTSIDE: u32 = 1 << 8;
    pub const SLOW_2: u32 = 1 << 9;
    pub const LISTENS: u32 = 1 << 10;
    pub const REACHED: u32 = 1 << 11;
    pub const OVERFLOWED: u32 = 1 << 12;
}

/// The interrupt lines.
const LINES: [u32; 6] = [4, 5, 6, 14, 15, 16];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Timer {
    pub mode: u32,
    pub target: u32,
    /// The count at the time `since`.
    count: u32,
    since: u64,
    /// Cycles of the main processor for a line of the picture.
    line: u64,
}

kept!(Timer {
    mode,
    target,
    count,
    since,
    line
});

impl Default for Timer {
    fn default() -> Self {
        Self {
            mode: 0,
            target: 0,
            count: 0,
            since: 0,
            line: NTSC.line,
        }
    }
}

impl Timer {
    pub fn is_possible(&self, latest: u64) -> bool {
        let known = Timing::all().iter().any(|timing| timing.line == self.line);
        known && self.since <= latest
    }

    /// Cycles for a step, as a fraction.
    fn step(&self, number: usize) -> (u64, u64) {
        let outside = self.mode & mode::OUTSIDE != 0;
        match number {
            // 13.5 MHz out of 36.864
            0 if outside => (36_864, 13_500),
            1 | 3 if outside => (self.line, RATIO),
            2 if self.mode & mode::SLOW_2 != 0 => (8, 1),
            4 | 5 => ([1, 8, 16, 256][self.mode as usize >> 13 & 3], 1),
            _ => (1, 1),
        }
    }

    fn limit(number: usize) -> u64 {
        if number < 3 {
            1 << 16
        } else {
            1 << 32
        }
    }

    /// After how many steps the count begins again.
    fn period(&self, number: usize) -> u64 {
        if self.mode & mode::RESET != 0 && self.target != 0 {
            u64::from(self.target)
        } else {
            Self::limit(number)
        }
    }

    fn now(&self, number: usize, now: u64) -> u64 {
        let (cycles, steps) = self.step(number);
        let passed = (now - self.since) * steps / cycles;
        (u64::from(self.count) + passed) % self.period(number)
    }
}

fn timer_at(at: u32) -> (usize, u32) {
    let first = if at & 0xF00 == 0x400 { 3 } else { 0 };
    ((at >> 4 & 3).min(2) as usize + first, at >> 2 & 3)
}

impl Side {
    pub fn read_timer(&mut self, at: u32) -> u32 {
        let (number, register) = timer_at(at);
        let now = self.now();
        let timer = &mut self.timers[number];
        match register {
            0 => timer.now(number, now) as u32,
            1 => {
                let value = timer.mode;
                timer.mode &= !(mode::REACHED | mode::OVERFLOWED);
                value
            }
            _ => timer.target,
        }
    }

    pub fn write_timer(&mut self, at: u32, value: u32) {
        let (number, register) = timer_at(at);
        let value = if number < 3 { value & 0xFFFF } else { value };
        self.set_timer(number, register, value);
    }

    pub fn timer_count(&self, number: usize) -> u32 {
        self.timers[number].now(number, self.now()) as u32
    }

    /// The lines of the picture take another time.
    pub fn set_line(&mut self, cycles: u64) {
        let now = self.now();
        for number in 0..self.timers.len() {
            let timer = &mut self.timers[number];
            timer.count = timer.now(number, now) as u32;
            (timer.since, timer.line) = (now, cycles);
            self.plan_timer(number);
        }
    }

    /// Register 0 is the count, 1 the mode, 2 the target.
    pub fn set_timer(&mut self, number: usize, register: u32, value: u32) {
        let now = self.now();
        let timer = &mut self.timers[number];
        match register {
            0 => (timer.count, timer.since) = (value, now),
            1 => {
                timer.mode = value & 0x63FF | mode::LISTENS;
                (timer.count, timer.since) = (0, now);
            }
            _ => {
                timer.count = timer.now(number, now) as u32;
                (timer.target, timer.since) = (value, now);
            }
        }
        self.plan_timer(number);
    }

    fn plan_timer(&mut self, number: usize) {
        self.cancel(Due::Timer(number));
        let now = self.now();
        let timer = &self.timers[number];
        if timer.mode & (mode::ON_TARGET | mode::ON_OVERFLOW) == 0 {
            return;
        }
        let (cycles, steps) = timer.step(number);
        let count = timer.now(number, now);
        let period = timer.period(number);
        let target = u64::from(timer.target);
        let left = if timer.mode & mode::ON_TARGET != 0 && count < target {
            target - count
        } else {
            period - count
        };
        self.plan((left * cycles).div_ceil(steps), Due::Timer(number));
    }

    pub fn timer_due(&mut self, number: usize) {
        let now = self.now();
        let timer = &mut self.timers[number];
        let target = u64::from(timer.target);
        let count = timer.now(number, now);
        let full = timer.mode & mode::RESET != 0;
        let reached = if full { count == 0 } else { count == target };
        let wanted = if reached {
            timer.mode |= mode::REACHED;
            timer.mode & mode::ON_TARGET != 0
        } else {
            timer.mode |= mode::OVERFLOWED;
            timer.mode & mode::ON_OVERFLOW != 0
        };
        // From here on the count is exact again.
        (timer.count, timer.since) = (count as u32, now);
        let listens = timer.mode & mode::LISTENS != 0;
        if timer.mode & mode::REPEATS == 0 {
            timer.mode &= !mode::LISTENS;
        }
        if wanted && listens && !self.timer_function(number) {
            self.interrupt(LINES[number]);
        }
        self.plan_timer(number);
    }
}

pub const fn line(number: usize) -> u32 {
    LINES[number]
}
