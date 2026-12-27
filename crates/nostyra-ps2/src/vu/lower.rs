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

/// Numbers for all lower instructions: those of the large group have their own, the
/// others come behind them.
const OTHERS: u8 = 192;
/// It does nothing.
pub const NOTHING: u8 = 255;

pub const fn kind_of(op: Word) -> u8 {
    match op.0 >> 25 {
        // A move to the register that never changes: so programs say that nothing is to do.
        GROUP if op.number() == 112 && op.ft() == 0 => NOTHING,
        GROUP => op.number() as u8,
        other @ 0..=0x2F => OTHERS + other as u8,
        _ => NOTHING,
    }
}

const LQ: u8 = OTHERS;
const SQ: u8 = OTHERS + 1;
const ILW: u8 = OTHERS + 4;
const ISW: u8 = OTHERS + 5;
const IADDIU: u8 = OTHERS + 8;
const ISUBIU: u8 = OTHERS + 9;
pub const FCSET: u8 = OTHERS + 0x11;
pub const FSSET: u8 = OTHERS + 0x15;

impl Vu {
    fn integer(&self, number: usize) -> u32 {
        self.reg.vi[number & 15]
    }

    fn set_integer(&mut self, number: usize, value: u32) {
        self.reg.vi[number & 15] = value & 0xFFFF;
        self.reg.vi[0] = 0;
    }

    fn put_vector(&mut self, op: Word, value: &Vector) {
        self.write_vector((op.ft() as u8, op.fields() as u8), value);
    }

    /// The place in data memory that an integer register and a distance mean.
    fn place(&self, base: usize, distance: u32) -> u32 {
        self.integer(base).wrapping_add(distance) & 0xFFFF
    }

    fn load_integer(&self, at: u32, fields: u32) -> u32 {
        let vector = self.load(at);
        let place = (0..4).find(|i| fields >> (3 - i) & 1 != 0).unwrap_or(3);
        vector[place]
    }

    /// Does what an instruction says; `kind` is its `kind_of`. Vectors come before what
    /// the upper instruction writes.
    #[inline(always)]
    pub fn lower(&mut self, kind: u8, op: Word) {
        let (is, it, id) = (op.is(), op.it(), op.id());
        let fields = op.fields();
        let s = self.reg.vf[op.fs()];
        match kind {
            LQ => {
                let value = self.load(self.place(is, op.near()));
                self.put_vector(op, &value);
            }
            SQ => self.store(self.place(it, op.near()), fields, s),
            ILW => self.set_integer(it, self.load_integer(self.place(is, op.near()), fields)),
            ISW => self.store(self.place(is, op.near()), fields, [self.integer(it); 4]),
            IADDIU => self.set_integer(it, self.integer(is).wrapping_add(op.long())),
            ISUBIU => self.set_integer(it, self.integer(is).wrapping_sub(op.long())),
            48 => self.set_integer(id, self.integer(is).wrapping_add(self.integer(it))),
            49 => self.set_integer(id, self.integer(is).wrapping_sub(self.integer(it))),
            50 => {
                let number = ((op.0 << 21) as i32 >> 27) as u32;
                self.set_integer(it, self.integer(is).wrapping_add(number));
            }
            52 => self.set_integer(id, self.integer(is) & self.integer(it)),
            53 => self.set_integer(id, self.integer(is) | self.integer(it)),
            112 => self.put_vector(op, &s),
            113 => self.put_vector(op, &[s[1], s[2], s[3], s[0]]),
            116 => {
                let at = self.integer(is);
                self.set_integer(is, at.wrapping_add(1));
                let value = self.load(at);
                self.put_vector(op, &value);
            }
            118 => {
                let at = self.place(is, u32::MAX);
                self.set_integer(is, at);
                let value = self.load(at);
                self.put_vector(op, &value);
            }
            117 => {
                let at = self.integer(it);
                self.set_integer(it, at.wrapping_add(1));
                self.store(at, fields, s);
            }
            119 => {
                let at = self.place(it, u32::MAX);
                self.set_integer(it, at);
                self.store(at, fields, s);
            }
            124 => self.set_integer(it, s[op.fsf()]),
            125 => self.put_vector(op, &[self.integer(is) as i16 as u32; 4]),
            126 => self.set_integer(it, self.load_integer(self.integer(is), fields)),
            127 => self.store(self.integer(is), fields, [self.integer(it); 4]),
            128 => {
                self.reg.r = next_random(self.reg.r);
                self.put_vector(op, &[self.reg.r; 4]);
            }
            129 => self.put_vector(op, &[self.reg.r; 4]),
            130 => self.reg.r = ONE | s[op.fsf()] & 0x7F_FFFF,
            131 => self.reg.r = ONE | (self.reg.r ^ s[op.fsf()]) & 0x7F_FFFF,
            168 => self.set_integer(it, self.top),
            169 => self.set_integer(it, self.itop),
            _ => {}
        }
    }

    /// Writes one result of a pair.
    #[inline(always)]
    pub fn write_vector(&mut self, (number, fields): super::pair::Use, value: &Vector) {
        if number != 0 {
            let to = &mut self.reg.vf[number as usize & 31];
            put(to, u32::from(fields), value);
        }
    }
}
