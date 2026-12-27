//! Loads, stores, integers, and what else a lower instruction does, apart from branches,
//! flags and results that take long.

use super::pair::{Word, GROUP};
use super::upper::put;
use super::{Vector, Vu};
use crate::float;

const ONE: u32 = 0x3F80_0000;

/// The feedback shift register of 23 bits that `rnext` moves on. Its two taps are the
/// ones that make it go through all values; the console's own are not known here.
pub fn next_random(r: u32) -> u32 {
    let bit = (r >> 22 ^ r >> 4) & 1;
    ONE | (r << 1 | bit) & 0x7F_FFFF
}

/// A quotient or a root, and the bits it sets in the status register.
pub fn divided(op: Word, s: u32, t: u32) -> (u32, u32) {
    use super::status::{DIVIDED, INVALID};
    let is_zero = |bits: u32| float::operand(bits) << 1 == 0;
    let largest = (s ^ t) & 0x8000_0000 | float::LARGEST;
    let negative = if t >> 31 != 0 && !is_zero(t) {
        INVALID
    } else {
        0
    };
    match op.number() {
        120 if is_zero(t) => (largest, if is_zero(s) { INVALID } else { DIVIDED }),
        120 => (float::divide(s, t), 0),
        121 => (float::root(t), negative),
        _ if is_zero(t) => (largest, if is_zero(s) { INVALID } else { DIVIDED }),
        _ => (float::divide(s, float::root(t)), negative),
    }
}

/// What a lower instruction writes when the pair is over.
#[derive(Default)]
pub struct Lower {
    pub vector: Option<Vector>,
    pub integer: Option<u32>,
}

impl Vu {
    fn integer(&self, number: usize) -> u32 {
        self.reg.vi[number]
    }

    /// The place in data memory that an integer register and a distance mean.
    fn place(&self, base: usize, distance: u32) -> u32 {
        self.integer(base).wrapping_add(distance) & 0xFFFF
    }

    /// Does what the instruction says but for results, which come back.
    pub fn lower(&mut self, op: Word) -> Lower {
        let (is, it) = (op.is(), op.it());
        let fields = op.fields();
        let mut result = Lower::default();
        let mut integer = |value: u32| result.integer = Some(value & 0xFFFF);
        match op.0 >> 25 {
            0x00 => result.vector = Some(self.load(self.place(is, op.near()))),
            0x01 => self.store(self.place(it, op.near()), fields, self.reg.vf[op.fs()]),
            0x04 => integer(self.load_integer(self.place(is, op.near()), fields)),
            0x05 => self.store(self.place(is, op.near()), fields, [self.integer(it); 4]),
            0x08 => integer(self.integer(is).wrapping_add(op.long())),
            0x09 => integer(self.integer(is).wrapping_sub(op.long())),
            GROUP => return self.group(op),
            _ => {}
        }
        result
    }

    fn load_integer(&self, at: u32, fields: u32) -> u32 {
        let vector = self.load(at);
        let place = (0..4).find(|i| fields >> (3 - i) & 1 != 0).unwrap_or(3);
        vector[place]
    }

    fn group(&mut self, op: Word) -> Lower {
        let (is, it) = (op.is(), op.it());
        let fields = op.fields();
        let s = self.reg.vf[op.fs()];
        let mut result = Lower::default();
        let mut integer = |value: u32| result.integer = Some(value & 0xFFFF);
        match op.number() {
            48 => integer(self.integer(is).wrapping_add(self.integer(it))),
            49 => integer(self.integer(is).wrapping_sub(self.integer(it))),
            50 => integer(
                self.integer(is)
                    .wrapping_add(((op.0 << 21) as i32 >> 27) as u32),
            ),
            52 => integer(self.integer(is) & self.integer(it)),
            53 => integer(self.integer(is) | self.integer(it)),
            112 => result.vector = Some(s),
            113 => result.vector = Some([s[1], s[2], s[3], s[0]]),
            116 => {
                integer(self.integer(is).wrapping_add(1));
                result.vector = Some(self.load(self.integer(is)));
            }
            118 => {
                let at = self.place(is, u32::MAX);
                integer(at);
                result.vector = Some(self.load(at));
            }
            117 => {
                integer(self.integer(it).wrapping_add(1));
                self.store(self.integer(it), fields, s);
            }
            119 => {
                let at = self.place(it, u32::MAX);
                integer(at);
                self.store(at, fields, s);
            }
            124 => integer(s[op.fsf()]),
            125 => result.vector = Some([self.integer(is) as i16 as u32; 4]),
            126 => integer(self.load_integer(self.integer(is), fields)),
            127 => self.store(self.integer(is), fields, [self.integer(it); 4]),
            128 => {
                self.reg.r = next_random(self.reg.r);
                result.vector = Some([self.reg.r; 4]);
            }
            129 => result.vector = Some([self.reg.r; 4]),
            130 => self.reg.r = ONE | s[op.fsf()] & 0x7F_FFFF,
            131 => self.reg.r = ONE | (self.reg.r ^ s[op.fsf()]) & 0x7F_FFFF,
            168 => integer(self.top),
            169 => integer(self.itop),
            _ => {}
        }
        result
    }

    /// Writes one result of a pair.
    pub fn write_vector(&mut self, (number, fields): super::pair::Use, value: &Vector) {
        if number != 0 {
            put(&mut self.reg.vf[number as usize], u32::from(fields), value);
        }
    }
}
