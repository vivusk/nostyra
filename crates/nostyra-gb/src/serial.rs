//! The link port with nothing plugged in: bytes go out, ones come in.

use nostyra_core_kit::state_fields;

use crate::ppu_timing::NEVER;
use crate::timer::Timer;

const BITS: u64 = 8;

pub struct Serial {
    data: u8,
    control: u8,
    /// The counter's bits below this one make up one bit of the transfer.
    shift: u8,
    /// Counter value at the first bit, and the time of the last one.
    first: u64,
    pub done: u64,
    /// Bytes sent, for test programs that report this way.
    #[cfg(test)]
    pub sent: Vec<u8>,
}

state_fields!(Serial: data, control, shift, first, done);

impl Default for Serial {
    fn default() -> Self {
        Self {
            data: 0,
            control: 0,
            shift: 9,
            first: 0,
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
        let counter = timer.counter(clock);
        let bits = if counter < self.first {
            0
        } else {
            1 + ((counter - self.first) >> (self.shift & 15)).min(BITS - 1)
        };
        !(!u16::from(self.data) << bits) as u8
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
            self.shift = if color && value & 2 != 0 { 4 } else { 9 };
            self.start(clock, timer);
        }
    }

    fn start(&mut self, clock: u64, timer: &Timer) {
        let shift = u32::from(self.shift);
        self.first = ((timer.counter(clock) >> shift) + 1) << shift;
        self.done = timer.time_of(self.first + ((BITS - 1) << shift));
    }

    /// The transfer is clocked by the divider, so it stretches when that restarts.
    pub fn divider_restarted(&mut self, clock: u64, timer: &Timer) {
        if self.done != NEVER {
            self.start(clock, timer);
        }
    }
}
