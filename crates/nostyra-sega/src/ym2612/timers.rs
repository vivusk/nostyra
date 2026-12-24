//! The two timers, by which programs keep the beat.

use nostyra_core_kit::state_fields;

use super::SAMPLE;

#[derive(Clone, Copy, Default)]
struct Timer {
    /// Samples from one overflow to the next.
    period: i32,
    running: bool,
    /// Whether an overflow sets the flag.
    enabled: bool,
    flag: bool,
    /// Clock of the next overflow.
    next: i32,
}

state_fields!(Timer: period, running, enabled, flag, next);

impl Timer {
    /// Returns whether it has gone over.
    fn catch_up(&mut self, now: i32) -> bool {
        let over = self.running && now >= self.next;
        if over {
            let length = self.period * SAMPLE;
            self.next += ((now - self.next) / length + 1) * length;
            self.flag |= self.enabled;
        }
        over
    }

    fn next_flag(&self) -> i32 {
        if self.running && self.enabled && !self.flag {
            self.next
        } else {
            i32::MAX
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Timers {
    a: Timer,
    b: Timer,
    /// Upper eight and lower two bits of timer A.
    a_value: u16,
    /// Timer A has gone over, but channel 3 has not heard of it yet.
    pub(super) unheard: bool,
}

state_fields!(Timers: a, b, a_value, unheard);

impl Default for Timers {
    fn default() -> Self {
        let timer = |period| Timer {
            period,
            ..Timer::default()
        };
        Self {
            a: timer(0x400),
            b: timer(0x1000),
            a_value: 0,
            unheard: false,
        }
    }
}

impl Timers {
    pub(super) fn catch_up(&mut self, now: i32) {
        self.unheard |= self.a.catch_up(now);
        self.b.catch_up(now);
    }

    pub(super) fn flags(&self) -> u8 {
        u8::from(self.a.flag) | u8::from(self.b.flag) << 1
    }

    pub(super) fn next_flag(&self) -> i32 {
        self.a.next_flag().min(self.b.next_flag())
    }

    /// How many samples from `clock` on channel 3 hears of an overflow of timer A.
    pub(super) fn samples_until_overflow(&self, clock: i32) -> i32 {
        if self.unheard {
            1
        } else if self.a.running {
            ((self.a.next - clock + SAMPLE - 1) / SAMPLE).max(1)
        } else {
            i32::MAX
        }
    }

    /// New periods count from the next overflow on.
    pub(super) fn write(&mut self, register: u8, value: u8, now: i32) {
        self.catch_up(now);
        match register {
            0x24 => self.a_value = self.a_value & 3 | u16::from(value) << 2,
            0x25 => self.a_value = self.a_value & 0x3FC | u16::from(value & 3),
            _ => self.b.period = (0x100 - i32::from(value)) * 16,
        }
        self.a.period = 0x400 - i32::from(self.a_value);
    }

    pub(super) fn write_control(&mut self, value: u8, now: i32) {
        self.catch_up(now);
        for (bit, timer) in [&mut self.a, &mut self.b].into_iter().enumerate() {
            let on = |shift: usize| value >> (bit + shift) & 1 != 0;
            if on(0) && !timer.running {
                timer.next = now + timer.period * SAMPLE;
            }
            timer.running = on(0);
            timer.enabled = on(2);
            timer.flag &= !on(4);
        }
    }

    pub(super) fn rebase(&mut self, clocks: i32) {
        self.catch_up(clocks);
        for timer in [&mut self.a, &mut self.b] {
            timer.next = if timer.running {
                timer.next - clocks
            } else {
                0
            };
        }
    }

    /// Repairs values from a damaged state.
    pub(super) fn limit(&mut self, now: i32) {
        self.a_value &= 0x3FF;
        for timer in [&mut self.a, &mut self.b] {
            timer.period = timer.period.clamp(1, 0x1000);
            let end = now + 0x1001 * SAMPLE;
            timer.next = timer.next.clamp(now - end, end);
        }
    }
}
