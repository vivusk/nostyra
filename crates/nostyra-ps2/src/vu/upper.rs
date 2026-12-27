//! Calculations on vectors.

use super::pair::Word;
use super::{status, Registers, Vector};
use crate::float;

const SIGN: u32 = 0x8000_0000;

/// What an upper instruction gives.
pub struct Calculated {
    pub value: Vector,
    /// The accumulator gets it instead of a register.
    pub accumulator: bool,
}

/// The flags of a result: signs in bits 4 to 7, zeros in bits 0 to 3, x highest.
pub fn flags_of(value: &Vector, fields: u32) -> u32 {
    let mut flags = 0;
    for (i, bits) in value.iter().enumerate() {
        let bit = 3 - i;
        flags |= (bits >> 31) << (bit + 4) | u32::from(bits & !SIGN == 0) << bit;
    }
    flags & (fields | fields << 4)
}

/// The two bits of the status register that belong to such flags.
pub fn status_of(mac: u32) -> u32 {
    (u32::from(mac & 15 != 0) * status::ZERO) | (u32::from(mac & 0xF0 != 0) * status::SIGN)
}

fn each(f: impl Fn(usize) -> u32) -> Vector {
    std::array::from_fn(f)
}

impl Registers {
    /// Does what an upper instruction says, without writing the result anywhere.
    /// `None`: it has none.
    pub fn calculate(&self, op: Word) -> Option<Calculated> {
        let number = op.number();
        let (s, t) = (&self.vf[op.fs()], &self.vf[op.ft()]);
        // The second operand: a field for all, Q, I, or a whole register.
        let second = match number {
            0..=27 | 64..=79 | 88..=91 => [t[op.one()]; 4],
            28 | 32 | 33 | 36 | 37 | 92 | 96 | 97 | 100 | 101 => [self.q; 4],
            29..=31 | 34 | 35 | 38 | 39 | 94 | 98 | 99 | 102 | 103 => [self.i; 4],
            _ => *t,
        };
        let product = |i: usize| float::multiply(s[i], second[i]);
        let value = match number {
            0..=3 | 32 | 34 | 40 | 64..=67 | 96 | 98 | 104 => each(|i| float::add(s[i], second[i])),
            4..=7 | 36 | 38 | 44 | 68..=71 | 100 | 102 | 108 => {
                each(|i| float::subtract(s[i], second[i]))
            }
            8..=11 | 33 | 35 | 41 | 72..=75 | 97 | 99 | 105 => {
                each(|i| float::add(self.acc[i], product(i)))
            }
            12..=15 | 37 | 39 | 45 | 76..=79 | 101 | 103 | 109 => {
                each(|i| float::subtract(self.acc[i], product(i)))
            }
            16..=19 | 29 | 43 => each(|i| float::larger(s[i], second[i])),
            20..=23 | 31 | 47 => each(|i| float::smaller(s[i], second[i])),
            24..=28 | 30 | 42 | 88..=92 | 94 | 106 => each(product),
            46 | 110 => {
                let crossed = [
                    float::multiply(s[1], t[2]),
                    float::multiply(s[2], t[0]),
                    float::multiply(s[0], t[1]),
                    0,
                ];
                if number == 46 {
                    each(|i| float::subtract(self.acc[i], crossed[i]))
                } else {
                    crossed
                }
            }
            80..=83 => each(|i| float::from_integer(s[i], [0, 4, 12, 15][op.one()])),
            84..=87 => each(|i| float::to_integer(s[i], [0, 4, 12, 15][op.one()])),
            93 => each(|i| s[i] & !SIGN),
            _ => return None,
        };
        Some(Calculated {
            value,
            accumulator: number >= 64 && !matches!(number, 80..=87 | 93),
        })
    }

    /// The six bits of `clip`: whether x, y and z lie outside of plus and minus w.
    pub fn clipped(&self, op: Word) -> u32 {
        let (s, t) = (&self.vf[op.fs()], &self.vf[op.ft()]);
        let limit = float::order_of_value(t[3] & !SIGN);
        (0..3).fold(0, |flags, i| {
            let value = float::order_of_value(s[i]);
            // The lowest value of all has no counterpart; it does not appear.
            flags
                | u32::from(value > limit) << (i * 2)
                | u32::from(value < below(limit)) << (i * 2 + 1)
        })
    }
}

/// The key of a number's negative counterpart.
fn below(order: i32) -> i32 {
    if order == 0 {
        0
    } else {
        !order
    }
}

/// Puts the fields that an instruction means into a register.
#[inline(always)]
pub fn put(to: &mut Vector, fields: u32, value: &Vector) {
    for i in 0..4 {
        if fields >> (3 - i) & 1 != 0 {
            to[i] = value[i];
        }
    }
}
