//! The link port with nothing plugged in: bytes go out, ones come in.

use nostyra_core_kit::state_fields;

use crate::ppu_timing::NEVER;
use crate::timer::Timer;

const BITS: u64 = 8;

#[derive(Clone)]
pub struct Serial {
    data: u8,
    control: u8,
    /// The counter's bits below this one make up half a bit of the transfer.
    shift: u8,
    /// Counter value and time at the last bit.
    last: u64,
    pub done: u64,
    /// Bytes sent, for test programs that report this way.
    #[cfg(test)]
    pub sent: Vec<u8>,
}

state_fields!(Serial: data, control, shift, last, done);

impl Default for Serial {
    fn default() -> Self {
        Self {
            data: 0,
            control: 0,
            shift: 8,
            last: 0,
            done: NEVER,
            #[cfg(test)]
            sent: Vec::new(),
        }
    }
}

impl Serial {
    pub fn settle(&mut self, clock: u64) -> bool {
        let done = clock >= self.done;
        if done {
            self.done = NEVER;
            self.data = 0xFF;
            self.control &= 0x7F;
        }
        done
    }

    pub fn read(&self, register: u8, clock: u64, timer: &Timer, color: bool) -> u8 {
        if register == 2 {
            return self.control | if color { 0x7C } else { 0x7E };
        }
        if self.done == NEVER {
            return self.data;
        }
        let bits = BITS - self.halves_left(clock, timer).div_ceil(2).min(BITS);
        !(!u16::from(self.data) << bits) as u8
    }

    /// When the next bit may come in.
    pub fn next_shift(&self, clock: u64, timer: &Timer) -> u64 {
        if self.done == NEVER {
            return NEVER;
        }
        let shift = self.shift & 15;
        timer.time_of(((timer.counter(clock) >> shift) + 1) << shift)
    }

    pub fn write(&mut self, register: u8, value: u8, clock: u64, timer: &Timer, color: bool) {
        if register == 1 {
            self.data = value;
            return;
        }
        self.control = value & if color { 0x83 } else { 0x81 };
        self.done = NEVER;
        // Without our own clock the transfer waits for the other side forever.
        if value & 0x81 == 0x81 {
            #[cfg(test)]
            self.sent.push(self.data);
            self.shift = if color && value & 2 != 0 { 3 } else { 8 };
            self.start(clock, timer);
        }
    }

    fn start(&mut self, clock: u64, timer: &Timer) {
        self.finish_after(2 * BITS, clock, timer);
    }

    fn halves_left(&self, clock: u64, timer: &Timer) -> u64 {
        let shift = self.shift & 15;
        (self.last >> shift).saturating_sub(timer.counter(clock) >> shift)
    }

    fn finish_after(&mut self, halves: u64, clock: u64, timer: &Timer) {
        let shift = self.shift & 15;
        self.last = ((timer.counter(clock) >> shift) + halves) << shift;
        self.done = timer.time_of(self.last);
    }

    /// For states from damaged files.
    pub fn repair_times(&mut self, clock: u64, timer: &Timer) {
        self.shift = if self.shift == 3 { 3 } else { 8 };
        if self.done != NEVER {
            let all = (2 * BITS) << self.shift;
            self.last = self.last.min(timer.counter(clock) + all);
            self.done = timer.time_of(self.last);
        }
    }

    /// The counter goes on at another speed.
    pub fn follow_timer(&mut self, timer: &Timer) {
        if self.done != NEVER {
            self.done = timer.time_of(self.last);
        }
    }

    /// The divider clocks the transfer. When it goes to zero, that is one more edge if the
    /// bit it watches was set.
    pub fn restart_divider(&mut self, clock: u64, before: &Timer, after: &Timer) {
        if self.done != NEVER {
            let edge = before.counter(clock) >> (self.shift & 15).saturating_sub(1) & 1;
            let left = self.halves_left(clock, before).max(1) - edge;
            self.finish_after(left, clock, after);
        }
    }
}
