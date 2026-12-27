//! The instructions with vectors that the translators ask for: moves, bits and integers.
//! See `asm`, and `numbers` for the rest.

use super::asm::Asm;
use super::code::Kind;
use crate::float;
use crate::jit::translate::names::{Lanes, Reg, RAM};
use crate::jit::translate::vectors::{HIGHEST, LOWEST, QUOTIENTS};

macro_rules! same {
    ($($name:ident $code:literal)*) => {
        $(pub fn $name(&mut self, d: Reg, n: Reg, m: Reg) {
            self.two($code, d, n, m);
        })*
    };
}
/// By the size of the parts: bytes, halves, words, doubles.
macro_rules! parts {
    ($($name:ident $codes:expr;)*) => {
        $(pub fn $name(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
            self.two($codes[lanes as usize], d, n, m);
        })*
    };
}
/// Shifts by a constant.
macro_rules! shifts {
    ($($name:ident $codes:expr;)*) => {
        $(pub fn $name(&mut self, lanes: Lanes, d: Reg, n: Reg, by: u32) {
            self.vector(n);
            self.out.i32(by);
            self.out.simd($codes[lanes as usize]);
            self.keep(d);
        })*
    };
}

/// The bytes of words, of the first vector or, from 4 on, of the second.
pub(super) fn words(words: [u32; 4]) -> [u8; 16] {
    std::array::from_fn(|i| (words[i / 4] * 4) as u8 + (i % 4) as u8)
}

/// Bytes of parts of `size` bytes, by turns from both vectors: `pick(i)` of each.
fn turns(size: usize, pick: impl Fn(usize) -> usize) -> [u8; 16] {
    std::array::from_fn(|at| {
        let (part, byte) = (at / size, at % size);
        (part % 2 * 16 + pick(part / 2) * size + byte) as u8
    })
}

/// The parts `pick(i)` of the first vector, then those of the second.
fn gathered(size: usize, pick: impl Fn(usize) -> usize) -> [u8; 16] {
    std::array::from_fn(|at| {
        let (part, byte, half) = (at / size, at % size, 8 / size);
        (part / half * 16 + pick(part % half) * size + byte) as u8
    })
}

impl Asm {
    /// The value of a register onto the stack.
    pub(super) fn vector(&mut self, reg: Reg) {
        match reg {
            HIGHEST => self.out.vector([float::LARGEST; 4]),
            LOWEST => self.out.vector([float::LARGEST | 1 << 31; 4]),
            _ => {
                let local = self.vector_name(reg);
                self.out.get(local);
            }
        }
    }

    /// From the stack into a register.
    pub(super) fn keep(&mut self, reg: Reg) {
        if reg == QUOTIENTS {
            self.quotients_change();
        }
        let local = self.vector_name(reg);
        self.out.set(local);
    }

    fn two(&mut self, code: u32, d: Reg, n: Reg, m: Reg) {
        self.vector(n);
        self.vector(m);
        self.out.simd(code);
        self.keep(d);
    }

    fn pick(&mut self, d: Reg, n: Reg, m: Reg, bytes: [u8; 16]) {
        self.vector(n);
        self.vector(m);
        self.out.shuffle(bytes);
        self.keep(d);
    }

    // ---- moves ----

    fn load_vector(&mut self, code: u32, align: u8, t: Reg, n: Reg, at: usize) {
        let place = self.near(n, at);
        let by = self.address(place);
        self.out.access_vector(code, align, by);
        self.keep(t);
    }

    pub fn ldr_q(&mut self, t: Reg, n: Reg, at: usize) {
        self.load_vector(0x00, 4, t, n, at);
    }

    pub fn ldr_s(&mut self, t: Reg, n: Reg, at: usize) {
        self.load_vector(0x5C, 2, t, n, at);
    }

    pub fn str_q(&mut self, t: Reg, n: Reg, at: usize) {
        let place = self.near(n, at);
        let by = self.address(place);
        self.vector(t);
        self.out.access_vector(0x0B, 4, by);
    }

    pub fn str_s(&mut self, t: Reg, n: Reg, at: usize) {
        let place = self.near(n, at);
        let by = self.address(place);
        self.vector(t);
        self.out.access_vector(0x5A, 2, by);
        self.out.op(0);
    }

    pub fn ldr_q_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let by = self.sum(n, m);
        self.out.access_vector(0x00, 4, by);
        self.keep(t);
    }

    pub fn ldr_s_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let by = self.sum(n, m);
        self.out.access_vector(0x5C, 2, by);
        self.keep(t);
    }

    pub fn str_q_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let by = self.sum(n, m);
        self.vector(t);
        self.out.access_vector(0x0B, 4, by);
    }

    /// The first word or two of a vector.
    fn store_first(&mut self, code: u32, align: u8, t: Reg, m: Reg) {
        let by = self.sum(RAM, m);
        self.vector(t);
        self.out.access_vector(code, align, by);
        self.out.op(0);
    }

    pub fn str_s_at(&mut self, t: Reg, _: Reg, m: Reg) {
        self.store_first(0x5A, 2, t, m);
    }

    pub fn str_d_at(&mut self, t: Reg, _: Reg, m: Reg) {
        self.store_first(0x5B, 3, t, m);
    }

    pub fn mov_q(&mut self, d: Reg, n: Reg) {
        if d != n {
            self.vector(n);
            self.keep(d);
        }
    }

    pub fn umov(&mut self, d: Reg, n: Reg, i: u32) {
        self.vector(n);
        self.out.lane(0x1B, i);
        self.put32(d);
    }

    pub fn fmov_w_s(&mut self, d: Reg, n: Reg) {
        self.umov(d, n, 0);
    }

    pub fn fmov_s_w(&mut self, d: Reg, n: Reg) {
        self.out.vector([0; 4]);
        self.get32(n);
        self.out.lane(0x1C, 0);
        self.keep(d);
    }

    pub fn umov_x_low(&mut self, d: Reg, n: Reg) {
        self.vector(n);
        self.out.lane(0x1D, 0);
        self.put(d);
    }

    pub fn umov_x_high(&mut self, d: Reg, n: Reg) {
        self.vector(n);
        self.out.lane(0x1D, 1);
        self.put(d);
    }

    pub fn ins_x(&mut self, d: Reg, i: u32, n: Reg) {
        self.vector(d);
        self.get(n);
        self.out.lane(0x1E, i);
        self.keep(d);
    }

    pub fn ins_w(&mut self, d: Reg, i: u32, n: Reg) {
        self.vector(d);
        self.get32(n);
        self.out.lane(0x1C, i);
        self.keep(d);
    }

    /// Word `j` of `n` into word `i` of `d`.
    pub fn ins(&mut self, d: Reg, i: u32, n: Reg, j: u32) {
        let from = std::array::from_fn(|at| if at as u32 == i { 4 + j } else { at as u32 });
        self.pick(d, d, n, words(from));
    }

    /// Half `j` of `n` into half `i` of `d`.
    pub fn ins_d(&mut self, d: Reg, i: u32, n: Reg, j: u32) {
        let from = std::array::from_fn(|at| {
            let at = at as u32;
            if at / 2 == i {
                4 + j * 2 + at % 2
            } else {
                at
            }
        });
        self.pick(d, d, n, words(from));
    }

    pub fn dup(&mut self, d: Reg, n: Reg, i: u32) {
        self.pick(d, n, n, words([i; 4]));
    }

    pub fn dup_w(&mut self, d: Reg, n: Reg) {
        self.get32(n);
        self.out.simd(0x11);
        self.keep(d);
    }

    // ---- bits and integers ----

    same! { and_q 0x4E orr_q 0x50 eor_q 0x51 smull_h 0xBC smull2_h 0xBD }

    pub fn not_q(&mut self, d: Reg, n: Reg) {
        self.vector(n);
        self.out.simd(0x4D);
        self.keep(d);
    }

    /// The words of `n` where those of `d` are all ones, else those of `m`.
    pub fn bsl(&mut self, d: Reg, n: Reg, m: Reg) {
        self.vector(n);
        self.vector(m);
        self.vector(d);
        self.out.simd(0x52);
        self.keep(d);
    }

    parts! {
        vadd [0x6E, 0x8E, 0xAE, 0xCE]; vsub [0x71, 0x91, 0xB1, 0xD1];
        cmgt [0x27, 0x31, 0x3B]; cmeq [0x23, 0x2D, 0x37];
        smax [0x78, 0x98, 0xB8]; smin [0x76, 0x96, 0xB6];
    }
    shifts! {
        shl [0x6B, 0x8B, 0xAB, 0xCB]; ushr [0x6D, 0x8D, 0xAD, 0xCD];
        sshr [0x6C, 0x8C, 0xAC, 0xCC];
    }

    /// Bytes and halves with a bound have instructions; words are calculated.
    pub fn sqadd(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        match lanes {
            Lanes::Bytes => self.two(0x6F, d, n, m),
            Lanes::Halves => self.two(0x8F, d, n, m),
            // Too large or too small: the sum has a sign that neither operand has.
            _ => self.held(0xAE, d, n, m, true),
        }
    }

    pub fn sqsub(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        match lanes {
            Lanes::Bytes => self.two(0x72, d, n, m),
            Lanes::Halves => self.two(0x92, d, n, m),
            _ => self.held(0xB1, d, n, m, false),
        }
    }

    fn held(&mut self, code: u32, d: Reg, n: Reg, m: Reg, sum: bool) {
        let result = self.spare(Kind::V128, 0);
        self.vector(n);
        self.out.i32(31);
        self.out.simd(0xAC);
        self.out.vector([i32::MAX as u32; 4]);
        self.out.simd(0x51);
        self.vector(n);
        self.vector(m);
        self.out.simd(code);
        self.out.tee(result);
        self.vector(n);
        self.out.get(result);
        self.out.simd(0x51);
        self.vector(m);
        if sum {
            self.out.get(result);
        } else {
            self.vector(n);
        }
        self.out.simd(0x51);
        self.out.simd(0x4E);
        self.out.i32(31);
        self.out.simd(0xAC);
        self.out.simd(0x52);
        self.keep(d);
    }

    /// Without a sign: no more is added than there is room for.
    pub fn uqadd(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        match lanes {
            Lanes::Bytes => self.two(0x70, d, n, m),
            Lanes::Halves => self.two(0x90, d, n, m),
            _ => {
                self.vector(n);
                self.vector(m);
                self.out.simd(0x4D);
                self.out.simd(0xB7);
                self.vector(m);
                self.out.simd(0xAE);
                self.keep(d);
            }
        }
    }

    pub fn uqsub(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        match lanes {
            Lanes::Bytes => self.two(0x73, d, n, m),
            Lanes::Halves => self.two(0x93, d, n, m),
            _ => {
                self.vector(n);
                self.vector(m);
                self.out.simd(0xB9);
                self.vector(m);
                self.out.simd(0xB1);
                self.keep(d);
            }
        }
    }

    /// The value without a sign; the lowest number, which has none, stays held.
    pub fn sqabs(&mut self, lanes: Lanes, d: Reg, n: Reg) {
        self.vector(n);
        if lanes == Lanes::Halves {
            self.out.simd(0x80);
            self.out.vector([0x7FFF_7FFF; 4]);
            self.out.simd(0x97);
        } else {
            self.out.simd(0xA0);
            self.out.vector([i32::MAX as u32; 4]);
            self.out.simd(0xB7);
        }
        self.keep(d);
    }

    /// The lower parts of both by turns, and the upper ones.
    pub fn zip1(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        self.pick(d, n, m, turns(1 << lanes as u32, |i| i));
    }

    pub fn zip2(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        let size = 1 << lanes as u32;
        self.pick(d, n, m, turns(size, |i| i + 8 / size));
    }

    /// The even parts of `n`, then those of `m`; and the odd ones.
    pub fn uzp1(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        self.pick(d, n, m, gathered(1 << lanes as u32, |i| i * 2));
    }

    pub fn uzp2(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        self.pick(d, n, m, gathered(1 << lanes as u32, |i| i * 2 + 1));
    }

    /// The even parts of both, by turns; and the odd ones.
    pub fn trn1(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        self.pick(d, n, m, turns(1 << lanes as u32, |i| i * 2));
    }

    pub fn trn2(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        self.pick(d, n, m, turns(1 << lanes as u32, |i| i * 2 + 1));
    }

    /// Sixteen bytes from byte `from` of `n` on, continued by `m`.
    pub fn ext(&mut self, d: Reg, n: Reg, m: Reg, from: u32) {
        self.pick(d, n, m, std::array::from_fn(|i| i as u8 + from as u8));
    }

    /// The four halves of each part turned around.
    pub fn rev_halves(&mut self, d: Reg, n: Reg) {
        let bytes = std::array::from_fn(|i| (i / 8 * 8 + (6 - i % 8 / 2 * 2) + i % 2) as u8);
        self.pick(d, n, n, bytes);
    }

    /// The words of both, held to 16 bits with a sign.
    pub fn narrow_words(&mut self, d: Reg, low: Reg, high: Reg) {
        self.two(0x85, d, low, high);
    }

    /// Sixteen bytes from byte `by` on of `low` and `high` side by side.
    pub fn funnel(&mut self, d: Reg, low: Reg, high: Reg, by: Reg) {
        let places = self.spare(Kind::V128, 0);
        self.vector(low);
        self.get32(by);
        self.out.i32(15);
        self.out.op(0x71);
        self.out.simd(0x0F);
        self.out
            .vector([0x0302_0100, 0x0706_0504, 0x0B0A_0908, 0x0F0E_0D0C]);
        self.out.simd(0x6E);
        self.out.tee(places);
        // Places outside of a vector give zeros.
        self.out.simd(0x0E);
        self.vector(high);
        self.out.get(places);
        self.out.vector([0x1010_1010; 4]);
        self.out.simd(0x71);
        self.out.simd(0x0E);
        self.out.simd(0x50);
        self.keep(d);
    }

    /// One bit for each byte of the vector on the stack, of which pairs of words are left.
    pub(super) fn narrow_to_bits(&mut self) {
        let halves = self.spare(Kind::V128, 0);
        self.out.tee(halves);
        self.out.get(halves);
        self.out.simd(0x65);
        self.out.simd(0x64);
    }
}
