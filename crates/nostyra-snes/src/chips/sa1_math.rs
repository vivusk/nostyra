//! The SA-1's arithmetic unit and variable-length bit reader.

use crate::chips::sa1::{set_byte, Sa1};
use crate::state_codec::state_fields;

const RESULT_BITS: u32 = 40;

/// 16-bit multiply, divide and 40-bit multiply-accumulate.
#[derive(Default)]
pub struct Arithmetic {
    mode: u8,
    left: u16,
    right: u16,
    result: u64,
    pub overflow: bool,
}

state_fields!(Arithmetic: mode, left, right, result, overflow);

impl Arithmetic {
    /// Writes $2250 + `register`; the last operand byte starts the operation.
    pub fn write(&mut self, register: u16, value: u8) {
        match register {
            0 => {
                self.mode = value & 3;
                if self.mode & 2 != 0 {
                    self.result = 0;
                }
            }
            1 | 2 => set_byte(&mut self.left, register == 2, value),
            3 => set_byte(&mut self.right, false, value),
            _ => {
                set_byte(&mut self.right, true, value);
                self.run();
            }
        }
    }

    fn run(&mut self) {
        let left = i64::from(self.left as i16);
        let product = left * i64::from(self.right as i16);
        if self.mode & 2 != 0 {
            let sum = self.result.wrapping_add(product as u64);
            // The flag is the carry out of the unsigned 40-bit accumulator, so any
            // negative sum sets it too.
            self.overflow = sum >> RESULT_BITS != 0;
            self.result = sum & ((1 << RESULT_BITS) - 1);
        } else if self.mode & 1 != 0 {
            // Signed by unsigned; the remainder is never negative.
            let divisor = i64::from(self.right);
            let (quotient, remainder) = if divisor == 0 {
                (0, 0)
            } else {
                (left.div_euclid(divisor), left.rem_euclid(divisor))
            };
            self.result = u64::from(remainder as u16) << 16 | u64::from(quotient as u16);
            self.left = 0;
        } else {
            self.result = u64::from(product as u32);
        }
        self.right = 0;
    }

    pub fn read(&self, byte: u16) -> u8 {
        (self.result >> (byte * 8)) as u8
    }
}

/// Reads fields of 1-16 bits from a packed stream in memory.
#[derive(Default)]
pub struct BitReader {
    control: u8,
    address: u32,
    bit: u32,
}

state_fields!(BitReader: control, address, bit);

impl BitReader {
    /// Writes $2258 + `register`.
    pub fn write(&mut self, register: u16, value: u8) {
        if register == 0 {
            self.control = value;
            if value & 0x80 == 0 {
                self.skip();
            }
        } else {
            let shift = (u32::from(register) - 1) * 8;
            self.address = self.address & !(0xFF << shift) | u32::from(value) << shift;
            if register == 3 {
                self.bit = 0;
            }
        }
    }

    fn skip(&mut self) {
        let length = match u32::from(self.control & 0x0F) {
            0 => 16,
            n => n,
        };
        let bit = self.bit % 8 + length;
        self.address = self.address.wrapping_add(bit / 8) & 0xFF_FFFF;
        self.bit = bit % 8;
    }
}

impl Sa1 {
    pub(super) fn read_bits(&mut self, high: bool) -> u8 {
        let at = self.bus.reader.address;
        let word = (0..3).fold(0, |word, i| {
            word | u32::from(self.map.peek(at.wrapping_add(i) & 0xFF_FFFF)) << (i * 8)
        });
        let field = word >> (self.bus.reader.bit % 8);
        if !high {
            return field as u8;
        }
        if self.bus.reader.control & 0x80 != 0 {
            self.bus.reader.skip();
        }
        (field >> 8) as u8
    }
}
