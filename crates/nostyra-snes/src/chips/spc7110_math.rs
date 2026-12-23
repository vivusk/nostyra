//! The SPC7110's multiplier and divider at $4820-$482F.

use crate::state_codec::state_fields;

#[derive(Default)]
pub struct Math {
    dividend: [u8; 4],
    multiplier: [u8; 2],
    divisor: [u8; 2],
    result: [u8; 4],
    remainder: [u8; 2],
    signed: bool,
}

state_fields!(Math: dividend, multiplier, divisor, result, remainder, signed);

impl Math {
    /// `register` counts from $4820. Results are there at once, so never busy.
    pub fn read(&self, register: u16) -> u8 {
        let at = usize::from(register);
        match at {
            0x0..=0x3 => self.dividend[at],
            0x4..=0x5 => self.multiplier[at - 4],
            0x6..=0x7 => self.divisor[at - 6],
            0x8..=0xB => self.result[at - 8],
            0xC..=0xD => self.remainder[at - 12],
            0xE => u8::from(self.signed),
            _ => 0,
        }
    }

    pub fn write(&mut self, register: u16, value: u8) {
        let at = usize::from(register);
        match at {
            0x0..=0x3 => self.dividend[at] = value,
            0x4..=0x5 => {
                self.multiplier[at - 4] = value;
                if at == 5 {
                    self.multiply();
                }
            }
            0x6..=0x7 => {
                self.divisor[at - 6] = value;
                if at == 7 {
                    self.divide();
                }
            }
            0xE => {
                *self = Self {
                    signed: value & 1 != 0,
                    ..Self::default()
                };
            }
            _ => {}
        }
    }

    fn multiply(&mut self) {
        let left = u16::from_le_bytes([self.dividend[0], self.dividend[1]]);
        let right = u16::from_le_bytes(self.multiplier);
        let product = if self.signed {
            i32::from(left as i16) * i32::from(right as i16)
        } else {
            (u32::from(left) * u32::from(right)) as i32
        };
        self.result = product.to_le_bytes();
    }

    fn divide(&mut self) {
        let dividend = u32::from_le_bytes(self.dividend);
        let divisor = u16::from_le_bytes(self.divisor);
        let (quotient, remainder) = if divisor == 0 {
            (0, dividend as u16)
        } else if self.signed {
            let (left, right) = (dividend as i32, i32::from(divisor as i16));
            (
                left.wrapping_div(right) as u32,
                left.wrapping_rem(right) as u16,
            )
        } else {
            let right = u32::from(divisor);
            (dividend / right, (dividend % right) as u16)
        };
        self.result = quotient.to_le_bytes();
        self.remainder = remainder.to_le_bytes();
    }
}
