//! The delta modulation channel: plays samples that it fetches itself, stopping the CPU.

use nostyra_core_kit::state_fields;

const PERIODS_NTSC: [u16; 16] = [
    428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54,
];
const PERIODS_PAL: [u16; 16] = [
    398, 354, 316, 298, 276, 236, 210, 198, 176, 148, 132, 118, 98, 78, 66, 50,
];

pub struct Dmc {
    pub irq_on: bool,
    pub looping: bool,
    pub period: u16,
    /// 0 to 127.
    pub level: u8,
    pub start: u16,
    pub length: u16,
    pub address: u16,
    pub bytes_left: u16,
    pub buffer: u8,
    pub buffer_full: bool,
    pub shift: u8,
    pub bits_left: u8,
    pub silent: bool,
    /// Clock of the next bit.
    pub next: i32,
    pub irq: bool,
}

impl Default for Dmc {
    fn default() -> Self {
        Self {
            irq_on: false,
            looping: false,
            period: PERIODS_NTSC[0],
            level: 0,
            start: 0xC000,
            length: 1,
            address: 0xC000,
            bytes_left: 0,
            buffer: 0,
            buffer_full: false,
            shift: 0,
            bits_left: 8,
            silent: true,
            next: 0,
            irq: false,
        }
    }
}

impl Dmc {
    pub fn write(&mut self, register: u16, value: u8, pal: bool) {
        match register {
            0 => {
                self.irq_on = value & 0x80 != 0;
                self.irq &= self.irq_on;
                self.looping = value & 0x40 != 0;
                let periods = if pal { PERIODS_PAL } else { PERIODS_NTSC };
                self.period = periods[usize::from(value & 0xF)];
            }
            1 => self.level = value & 0x7F,
            2 => self.start = 0xC000 | u16::from(value) << 6,
            _ => self.length = u16::from(value) << 4 | 1,
        }
    }

    pub fn enable(&mut self, on: bool) {
        self.irq = false;
        if !on {
            self.bytes_left = 0;
        } else if self.bytes_left == 0 {
            self.restart();
        }
    }

    fn restart(&mut self) {
        self.address = self.start;
        self.bytes_left = self.length;
    }

    /// Whether a byte has to be fetched right away.
    #[inline(always)]
    pub fn wants_byte(&self) -> bool {
        !self.buffer_full && self.bytes_left > 0
    }

    pub fn take_byte(&mut self, value: u8) {
        self.buffer = value;
        self.buffer_full = true;
        self.address = self.address.wrapping_add(1) | 0x8000;
        self.bytes_left -= 1;
        if self.bytes_left == 0 {
            if self.looping {
                self.restart();
            } else {
                self.irq = self.irq_on;
            }
        }
    }

    /// Clock at which the buffer will be empty and the next byte is fetched.
    pub fn next_fetch(&self) -> Option<i32> {
        (self.bytes_left > 0)
            .then(|| self.next + (i32::from(self.bits_left) - 1) * i32::from(self.period))
    }

    /// Whether the level can change before the buffer is next looked at.
    #[inline(always)]
    pub fn plays(&self) -> bool {
        !self.silent || self.buffer_full || self.bytes_left > 0
    }

    /// One bit; true if the buffer was emptied.
    #[inline(always)]
    pub fn clock(&mut self) -> bool {
        if !self.silent {
            if self.shift & 1 != 0 {
                if self.level <= 125 {
                    self.level += 2;
                }
            } else if self.level >= 2 {
                self.level -= 2;
            }
        }
        self.shift >>= 1;
        self.next += i32::from(self.period);
        self.bits_left -= 1;
        if self.bits_left > 0 {
            return false;
        }
        self.bits_left = 8;
        self.silent = !self.buffer_full;
        self.shift = self.buffer;
        std::mem::take(&mut self.buffer_full)
    }

    /// With nothing to play only the counter runs.
    pub fn skip_to(&mut self, end: i32) {
        if self.next < end {
            let period = i32::from(self.period);
            let bits = (end - self.next + period - 1) / period;
            self.next += bits * period;
            self.bits_left = ((i32::from(self.bits_left) - 1 - bits).rem_euclid(8) + 1) as u8;
        }
    }
}

state_fields!(Dmc: irq_on, looping, period, level, start, length, address, bytes_left, buffer,
    buffer_full, shift, bits_left, silent, next, irq);
