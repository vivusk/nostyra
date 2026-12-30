//! Calculations on vectors.

use super::pair::Word;
use super::{status, Registers, Vector};
use crate::float::{self, four, four::each};

const SIGN: u32 = 0x8000_0000;

/// What an upper instruction does.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Kind {
    #[default]
    Nothing,
    Clip,
    Add,
    Subtract,
    Multiply,
    AddProduct,
    SubtractProduct,
    Larger,
    Smaller,
    Outer,
    SubtractOuter,
    FromInteger,
    ToInteger,
    Size,
}

/// The second operand: a field for all four, Q, I, or a whole register.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Second {
    #[default]
    Whole,
    Field(u8),
    Quotient,
    Number,
}

/// An upper instruction, taken apart.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Upper {
    pub kind: Kind,
    pub second: Second,
    pub s: u8,
    pub t: u8,
    /// Bits behind the point of an integer.
    pub shift: u8,
    /// The accumulator gets the result instead of a register.
    pub accumulator: bool,
}

impl Upper {
    /// What the number of an instruction says about it.
    pub const fn of(number: u32) -> Self {
        let one = number & 3;
        Self {
            kind: match number {
                0..=3 | 32 | 34 | 40 | 64..=67 | 96 | 98 | 104 => Kind::Add,
                4..=7 | 36 | 38 | 44 | 68..=71 | 100 | 102 | 108 => Kind::Subtract,
                8..=11 | 33 | 35 | 41 | 72..=75 | 97 | 99 | 105 => Kind::AddProduct,
                12..=15 | 37 | 39 | 45 | 76..=79 | 101 | 103 | 109 => Kind::SubtractProduct,
                16..=19 | 29 | 43 => Kind::Larger,
                20..=23 | 31 | 47 => Kind::Smaller,
                24..=28 | 30 | 42 | 88..=92 | 94 | 106 => Kind::Multiply,
                46 => Kind::SubtractOuter,
                110 => Kind::Outer,
                80..=83 => Kind::FromInteger,
                84..=87 => Kind::ToInteger,
                93 => Kind::Size,
                95 => Kind::Clip,
                _ => Kind::Nothing,
            },
            second: match number {
                0..=27 | 64..=79 | 88..=91 => Second::Field(one as u8),
                28 | 32 | 33 | 36 | 37 | 92 | 96 | 97 | 100 | 101 => Second::Quotient,
                29..=31 | 34 | 35 | 38 | 39 | 94 | 98 | 99 | 102 | 103 => Second::Number,
                _ => Second::Whole,
            },
            s: 0,
            t: 0,
            shift: [0, 4, 12, 15][one as usize],
            accumulator: number >= 64 && !matches!(number, 80..=87 | 93),
        }
    }

    pub fn new(op: Word) -> Self {
        Self {
            s: op.fs() as u8,
            t: op.ft() as u8,
            ..Self::of(op.number())
        }
    }
}

/// The flags of a result: signs in bits 4 to 7, zeros in bits 0 to 3, x highest.
#[inline(always)]
pub fn flags_of(value: &Vector, fields: u32) -> u32 {
    const BITS: Vector = [8, 4, 2, 1];
    let signs = each(|i| u32::from(value[i] >> 31 != 0) * (BITS[i] << 4));
    let zeros = each(|i| u32::from(value[i] & !SIGN == 0) * BITS[i]);
    let all = each(|i| signs[i] | zeros[i]);
    (all[0] | all[1] | all[2] | all[3]) & (fields | fields << 4)
}

/// The two bits of the status register that belong to such flags.
pub fn status_of(mac: u32) -> u32 {
    (u32::from(mac & 15 != 0) * status::ZERO) | (u32::from(mac & 0xF0 != 0) * status::SIGN)
}

#[inline(always)]
fn outer(s: &Vector, t: &Vector) -> Vector {
    let mut all = four::multiply(&[s[1], s[2], s[0], 0], &[t[2], t[0], t[1], 0]);
    all[3] = 0;
    all
}

impl Registers {
    /// Does what an upper instruction says, without writing the result anywhere.
    /// `None`: it has none.
    #[inline(always)]
    pub fn calculate(&self, upper: &Upper) -> Option<Vector> {
        let (s, t) = (
            &self.vf[upper.s as usize & 31],
            &self.vf[upper.t as usize & 31],
        );
        let second = match upper.second {
            Second::Whole => *t,
            Second::Field(place) => [t[place as usize & 3]; 4],
            Second::Quotient => [self.q; 4],
            Second::Number => [self.i; 4],
        };
        let shift = u32::from(upper.shift);
        Some(match upper.kind {
            Kind::Nothing | Kind::Clip => return None,
            Kind::Add => four::add(s, &second),
            Kind::Subtract => four::subtract(s, &second),
            Kind::Multiply => four::multiply(s, &second),
            Kind::AddProduct => four::add(&self.acc, &four::multiply(s, &second)),
            Kind::SubtractProduct => four::subtract(&self.acc, &four::multiply(s, &second)),
            Kind::Larger => four::larger(s, &second),
            Kind::Smaller => four::smaller(s, &second),
            Kind::Outer => outer(s, t),
            Kind::SubtractOuter => four::subtract(&self.acc, &outer(s, t)),
            Kind::FromInteger => four::from_integers(s, shift),
            Kind::ToInteger => four::to_integers(s, shift),
            Kind::Size => each(|i| s[i] & !SIGN),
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

/// For each choice of fields the bits of a vector.
const CHOSEN: [Vector; 16] = {
    let mut all = [[0; 4]; 16];
    let mut fields = 0;
    while fields < 64 {
        if (fields / 4) >> (3 - fields % 4) & 1 != 0 {
            all[fields / 4][fields % 4] = u32::MAX;
        }
        fields += 1;
    }
    all
};

/// Puts the fields that an instruction means into a register.
#[inline(always)]
pub fn put(to: &mut Vector, fields: u32, value: &Vector) {
    let chosen = &CHOSEN[fields as usize & 15];
    *to = each(|i| to[i] & !chosen[i] | value[i] & chosen[i]);
}
