//! The divider and the timer that counts its edges.

use nostyra_core_kit::state_fields;

use crate::ppu_timing::NEVER;

const ENABLED: u8 = 4;
/// Clocks between an overflow and the reload with its interrupt.
const RELOAD: u64 = 4;

#[derive(Clone)]
pub struct Timer {
    /// Time the divider was zero.
    zero: u64,
    /// The processor and the timer run at double speed (1) or not (0).
    pub speed: u8,
    /// 256 between an overflow and the reload.
    count: u16,
    modulo: u8,
    control: u8,
    /// `count` is right for this time.
    counted: u64,
    reloaded: u64,
    /// Time of the next reload.
    pub next_reload: u64,
}

state_fields!(Timer: zero, speed, count, modulo, control, counted, reloaded, next_reload);

impl Timer {
    pub fn new() -> Self {
        Self {
            zero: 0,
            speed: 0,
            count: 0,
            modulo: 0,
            control: 0,
            counted: 0,
            reloaded: 0,
            next_reload: NEVER,
        }
    }

    /// The 16-bit counter behind the divider, in processor clocks (without wrapping).
    pub fn counter(&self, clock: u64) -> u64 {
        clock.saturating_sub(self.zero) << (self.speed & 1)
    }

    /// Time at which the counter reaches a value.
    pub fn time_of(&self, counter: u64) -> u64 {
        self.zero + (counter >> (self.speed & 1))
    }

    /// Starts with the counter at `value` at time `clock`, which must not be smaller.
    pub fn set_counter(&mut self, clock: u64, value: u64) {
        self.zero = clock - (value >> (self.speed & 1));
        self.counted = clock;
        self.schedule();
    }

    /// For states from damaged files.
    pub fn repair_times(&mut self, clock: u64) {
        const LONG: u64 = 1 << 20;
        self.count = self.count.min(256);
        self.zero = self.zero.min(clock);
        self.counted = self.counted.clamp(self.zero.max(clock - LONG), clock);
        self.reloaded = self.reloaded.min(clock);
        let near = clock - LONG..clock + LONG;
        if self.next_reload != NEVER && !near.contains(&self.next_reload) {
            self.schedule();
        }
    }

    /// An edge comes whenever the lowest so many bits of the counter are zero.
    fn shift(&self) -> u32 {
        [10, 4, 6, 8][usize::from(self.control & 3)]
    }

    fn delay(&self) -> u64 {
        RELOAD >> (self.speed & 1)
    }

    /// True if the timer interrupt came up.
    pub fn settle(&mut self, clock: u64) -> bool {
        let raised = clock >= self.next_reload;
        while clock >= self.next_reload {
            self.count = u16::from(self.modulo);
            self.reloaded = self.next_reload;
            self.counted = self.next_reload;
            self.schedule();
        }
        if self.control & ENABLED != 0 && clock > self.counted {
            let shift = self.shift();
            let edges = (self.counter(clock) >> shift) - (self.counter(self.counted) >> shift);
            self.count = (u64::from(self.count) + edges).min(256) as u16;
        }
        self.counted = self.counted.max(clock);
        raised
    }

    fn schedule(&mut self) {
        self.next_reload = if self.count >= 256 {
            // Overflowed by hand, right now.
            self.counted + self.delay()
        } else if self.control & ENABLED != 0 {
            let shift = self.shift();
            let edge = (self.counter(self.counted) >> shift) + 256 - u64::from(self.count);
            self.time_of(edge << shift) + self.delay()
        } else {
            NEVER
        };
    }

    /// The bit whose falling edges are counted.
    fn signal(&self, clock: u64) -> bool {
        self.control & ENABLED != 0 && self.counter(clock) >> (self.shift() - 1) & 1 != 0
    }

    fn is_reloading(&self, clock: u64) -> bool {
        self.reloaded != 0 && clock - self.reloaded < self.delay()
    }

    pub fn read_divider(&self, clock: u64) -> u8 {
        (self.counter(clock) >> 8) as u8
    }

    /// Call `settle` first; the same goes for all below.
    pub fn read(&self, register: u8) -> u8 {
        match register {
            5 => self.count as u8,
            6 => self.modulo,
            _ => 0xF8 | self.control,
        }
    }

    pub fn write(&mut self, register: u8, value: u8, clock: u64) {
        match register {
            5 => {
                if !self.is_reloading(clock) {
                    self.count = value.into();
                    self.schedule();
                }
            }
            6 => {
                self.modulo = value;
                if self.is_reloading(clock) {
                    self.count = value.into();
                    self.schedule();
                }
            }
            _ => {
                let was = self.signal(clock);
                self.control = value & 7;
                // A reload that is already on its way comes in any case.
                if self.count < 256 {
                    self.count += u16::from(was && !self.signal(clock));
                    self.schedule();
                }
            }
        }
    }

    /// The other speed, after a pause without steps. The divider was restarted just before.
    pub fn change_speed(&mut self, pause: u64) {
        self.speed ^= 1;
        self.zero += pause;
        self.counted += pause;
        self.schedule();
    }

    pub fn restart_divider(&mut self, clock: u64) {
        let falls = self.signal(clock);
        self.zero = clock;
        if self.count < 256 {
            self.count += u16::from(falls);
            self.schedule();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_state_does_not_put_the_reload_out_of_reach() {
        const NOW: u64 = 1 << 21;
        let mut timer = Timer::new();
        timer.set_counter(NOW, 0);
        timer.write(7, ENABLED, NOW);
        let planned = timer.next_reload;
        for damaged in [0, NOW + (1 << 30), NEVER - 1] {
            timer.next_reload = damaged;
            timer.repair_times(NOW);
            assert_eq!(timer.next_reload, planned);
        }
    }
}
