//! The four timers.
//!
//! A running timer is a number and the time when it had that value. It is only looked at
//! when a program reads it, or when an overflow has consequences.

use nostyra_core_kit::state_fields;

use crate::console::{Console, IRQ_TIMER};
use crate::dma::Dma;
use crate::sound::Sound;

/// Clocks from the start of a write until the timer has the value.
const WRITE: u64 = 1;
/// Clocks from then until a timer that was started counts.
const START_DELAY: u64 = 1;

const FULL: u64 = 0x1_0000;

#[derive(Default)]
pub struct Timer {
    pub reload: u16,
    pub control: u8,
    counter: u16,
    since: u64,
}

state_fields!(Timer: reload, control, counter, since);

impl Timer {
    pub fn is_on(&self) -> bool {
        self.control & 0x80 != 0
    }

    fn cascades(&self) -> bool {
        self.control & 4 != 0
    }

    fn interrupts(&self) -> bool {
        self.control & 0x40 != 0
    }

    /// Clocks per count, as a shift.
    fn shift(&self) -> u32 {
        [0, 6, 8, 10][usize::from(self.control & 3)]
    }

    /// Runs by the clock, not by another timer.
    fn is_clocked(&self) -> bool {
        self.is_on() && !self.cascades()
    }

    /// The time of the next overflow, and the time between all further ones.
    pub fn overflow(&self) -> Option<(u64, u64)> {
        self.is_clocked().then(|| {
            let left = FULL - u64::from(self.counter);
            let period = FULL - u64::from(self.reload);
            (self.since + (left << self.shift()), period << self.shift())
        })
    }

    /// Adds counts; gives the number of overflows.
    fn count(&mut self, counts: u64) -> u64 {
        let total = u64::from(self.counter) + counts;
        if total < FULL {
            self.counter = total as u16;
            return 0;
        }
        let period = FULL - u64::from(self.reload);
        let over = total - FULL;
        self.counter = self.reload.wrapping_add((over % period) as u16);
        1 + over / period
    }

    /// Brings a clocked timer to the present.
    fn run_to(&mut self, clock: u64) -> u64 {
        if clock <= self.since {
            return 0;
        }
        let counts = (clock - self.since) >> self.shift();
        self.since += counts << self.shift();
        self.count(counts)
    }

    /// For times from a damaged file.
    pub fn repair(&mut self, clock: u64) {
        self.since = self.since.clamp(clock.saturating_sub(1 << 26), clock + 8);
    }
}

#[derive(Default)]
pub struct Timers {
    pub all: [Timer; 4],
}

state_fields!(Timers: all);

impl Timers {
    /// When an overflow has to be handled on time.
    pub fn next_event(&self, sound: &Sound, dma: &Dma) -> u64 {
        let mut next = u64::MAX;
        for (index, timer) in self.all.iter().enumerate() {
            let Some((first, period)) = timer.overflow() else {
                continue;
            };
            let feeds = self
                .all
                .get(index + 1)
                .is_some_and(|above| above.is_on() && above.cascades());
            if timer.interrupts() || feeds {
                next = next.min(first);
            } else if index < 2 {
                if let Some(count) = sound.overflows_until_request(index, dma.feeds_sound()) {
                    next = next.min(first + count * period);
                }
            }
        }
        next
    }
}

impl Console {
    pub(crate) fn run_timers(&mut self, clock: u64) {
        let mut carried = 0;
        for index in 0..4 {
            let timer = &mut self.timers.all[index];
            let overflows = if !timer.is_on() {
                0
            } else if index > 0 && timer.cascades() {
                timer.count(carried)
            } else {
                if index < 2 {
                    if let Some((first, period)) = timer.overflow() {
                        if first <= clock {
                            let count = 1 + (clock - first) / period;
                            self.sound.play_samples(index, first, period, count);
                        }
                    }
                }
                timer.run_to(clock)
            };
            carried = overflows;
            if overflows > 0 {
                self.timers_due = 0;
            }
            if overflows > 0 && self.timers.all[index].interrupts() {
                self.request(IRQ_TIMER << index, clock);
            }
        }
        for fifo in 0..2 {
            if self.sound.wants_samples(fifo) {
                self.start_sound_dma(fifo, clock);
            }
        }
    }

    pub(crate) fn read_timer(&mut self, index: usize, clock: u64) -> u16 {
        self.run_timers(clock);
        // The value changes all the time, so a loop that reads it cannot be skipped.
        self.waiting.until = 0;
        self.timers.all[index].counter
    }

    pub(crate) fn write_timer_control(&mut self, index: usize, value: u8, clock: u64) {
        let clock = clock + WRITE;
        self.run_timers(clock);
        let timer = &mut self.timers.all[index];
        let was_on = timer.is_on();
        let old = (timer.cascades(), timer.shift());
        timer.control = value & 0xC7;
        if index == 0 {
            timer.control &= !4;
        }
        if timer.is_on() && !was_on {
            timer.counter = timer.reload;
            timer.since = clock + START_DELAY;
        } else if (timer.cascades(), timer.shift()) != old {
            // A timer that cascaded has not looked at the clock until now.
            timer.since = clock;
        }
        self.timers_changed();
    }

    pub(crate) fn write_timer_reload(&mut self, index: usize, value: u16, clock: u64) {
        self.run_timers(clock + WRITE);
        self.timers.all[index].reload = value;
        self.timers_changed();
    }
}
