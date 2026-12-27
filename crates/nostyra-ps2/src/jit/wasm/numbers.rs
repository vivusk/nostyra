//! The instructions that calculate with numbers, and make flags of them; see `asm`.
//!
//! WebAssembly always rounds to the nearest number and knows denormals. So a sum is
//! calculated with what it lost, and taken back by one unit where it went too far; and a
//! product in double precision, which holds all of it, and is then cut. See `crate::float`
//! for the rules. Operands are in range here, and no denormals: `hold` sees to that.

use super::asm::Asm;
use super::code::Kind;
use super::vectors::words;
use crate::jit::translate::names::{Lanes, Reg};
use crate::jit::translate::vectors::{HIGHEST, LOWEST, V1, V2, V3};

const SIGNS: [u32; 4] = [1 << 31; 4];
const ABSOLUTE: [u32; 4] = [!(1 << 31); 4];
/// The lowest exponent of a number.
const SMALLEST: [u32; 4] = [0x0080_0000; 4];

const F32_ADD: u32 = 0xE4;
const F32_SUB: u32 = 0xE5;
const F32_LT: u32 = 0x43;
const F64_MUL: u32 = 0xF2;
const F64_DIV: u32 = 0xF3;
const PROMOTE: u32 = 0x5F;
const DEMOTE: u32 = 0x5E;
const AND: u32 = 0x4E;
const AND_NOT: u32 = 0x4F;
const XOR: u32 = 0x51;
const I32_ADD: u32 = 0xAE;
const I32_LT: u32 = 0x39;
const I32_GT: u32 = 0x3B;

impl Asm {
    fn new_number(&mut self, number: usize) -> u32 {
        self.spare(Kind::V128, number)
    }

    /// Numbers with the highest exponent become the largest ones, and those with the
    /// lowest one zeros.
    pub fn hold(&mut self, to: Reg, from: Reg) {
        self.smin(Lanes::Words, to, from, HIGHEST);
        self.vector(to);
        self.vector(LOWEST);
        self.out.simd(0xB7);
        self.without_denormals();
        self.keep(to);
    }

    /// What is too small, on the stack, becomes zero of its sign.
    fn without_denormals(&mut self) {
        let value = self.new_number(0);
        self.out.tee(value);
        self.out.get(value);
        self.out.vector(ABSOLUTE);
        self.out.simd(AND);
        self.out.vector(SMALLEST);
        self.out.simd(I32_LT);
        self.out.vector(ABSOLUTE);
        self.out.simd(AND);
        self.out.simd(AND_NOT);
    }

    /// `d = n + m`, or with the sign of `m` turned around.
    fn sum_of(&mut self, d: Reg, n: Reg, m: Reg, minus: bool) {
        let [other, sum, part] = [1, 2, 3].map(|i| self.new_number(i));
        self.vector(m);
        if minus {
            self.out.simd(0xE1);
        }
        self.out.set(other);
        self.vector(n);
        self.out.get(other);
        self.out.simd(F32_ADD);
        self.out.tee(sum);
        self.vector(n);
        self.out.simd(F32_SUB);
        self.out.set(part);
        // What the sum lost: exactly the rest, or no number if the sum is infinite.
        self.vector(n);
        self.out.get(sum);
        self.out.get(part);
        self.out.simd(F32_SUB);
        self.out.simd(F32_SUB);
        self.out.get(other);
        self.out.get(part);
        self.out.simd(F32_SUB);
        self.out.simd(F32_ADD);
        // It has the other sign, so the sum is too far from zero. One less in its bits is
        // the next number, which below infinity is the largest one.
        self.out.get(sum);
        self.out.vector(SIGNS);
        self.out.simd(AND);
        self.out.simd(XOR);
        self.out.vector([0; 4]);
        self.out.simd(0x46);
        self.out.simd(0x4D);
        self.out.get(sum);
        self.out.simd(I32_ADD);
        self.without_denormals();
        self.keep(d);
    }

    pub fn fadd(&mut self, d: Reg, n: Reg, m: Reg) {
        self.sum_of(d, n, m, false);
    }

    pub fn fsub(&mut self, d: Reg, n: Reg, m: Reg) {
        self.sum_of(d, n, m, true);
    }

    pub fn fadd_s(&mut self, d: Reg, n: Reg, m: Reg) {
        self.fadd(d, n, m);
    }

    pub fn fsub_s(&mut self, d: Reg, n: Reg, m: Reg) {
        self.fsub(d, n, m);
    }

    /// The first two words of a register, or the last two, in double precision.
    fn double(&mut self, reg: Reg, upper: bool) {
        self.vector(reg);
        if upper {
            self.vector(reg);
            self.out.shuffle(words([2, 3, 2, 3]));
        }
        self.out.simd(PROMOTE);
    }

    /// Leaves as much of the doubles on the stack as single precision holds.
    fn cut(&mut self) {
        self.out
            .vector([0xE000_0000, u32::MAX, 0xE000_0000, u32::MAX]);
        self.out.simd(AND);
    }

    /// Doubles that were cut become numbers of `d`: those of the spare registers 1 and 2,
    /// or only of the first.
    fn single(&mut self, d: Reg, both: bool) {
        let [low, high, upper] = [1, 2, 3].map(|i| self.new_number(i));
        let second = if both { high } else { low };
        self.out.get(low);
        self.out.get(second);
        self.out.shuffle(words([1, 3, 5, 7]));
        self.out.vector(ABSOLUTE);
        self.out.simd(AND);
        self.out.set(upper);
        self.out.get(low);
        self.out.simd(DEMOTE);
        if both {
            self.out.get(high);
            self.out.simd(DEMOTE);
            self.out.shuffle(words([0, 1, 4, 5]));
        }
        // What is too large is infinite now: one less is the largest number.
        self.out.get(upper);
        self.out.vector([0x47EF_FFFF; 4]);
        self.out.simd(I32_GT);
        self.out.simd(I32_ADD);
        // What is too small has to be told from the doubles, before it is rounded.
        self.out.get(upper);
        self.out.vector([0x3810_0000; 4]);
        self.out.simd(I32_LT);
        self.out.vector(ABSOLUTE);
        self.out.simd(AND);
        self.out.simd(AND_NOT);
        self.keep(d);
    }

    pub fn fmul(&mut self, d: Reg, n: Reg, m: Reg) {
        for (i, upper) in [(1, false), (2, true)] {
            self.double(n, upper);
            self.double(m, upper);
            self.out.simd(F64_MUL);
            self.cut();
            let to = self.new_number(i);
            self.out.set(to);
        }
        self.single(d, true);
    }

    /// All words of `n` times word `i` of `m`.
    pub fn fmul_one(&mut self, d: Reg, n: Reg, m: Reg, i: u32) {
        let factor = self.new_number(3);
        self.vector(m);
        self.vector(m);
        self.out.shuffle(words([i; 4]));
        self.out.simd(PROMOTE);
        self.out.set(factor);
        for (i, upper) in [(1, false), (2, true)] {
            self.double(n, upper);
            self.out.get(factor);
            self.out.simd(F64_MUL);
            self.cut();
            let to = self.new_number(i);
            self.out.set(to);
        }
        self.single(d, true);
    }

    fn first_words(&mut self, code: u32, d: Reg, n: Reg, m: Reg) {
        self.double(n, false);
        self.double(m, false);
        self.out.simd(code);
        self.cut();
        let to = self.new_number(1);
        self.out.set(to);
        self.single(d, false);
    }

    pub fn fmul_s(&mut self, d: Reg, n: Reg, m: Reg) {
        self.first_words(F64_MUL, d, n, m);
    }

    pub fn fdiv_s(&mut self, d: Reg, n: Reg, m: Reg) {
        self.first_words(F64_DIV, d, n, m);
    }

    /// A root is never out of range.
    pub fn fsqrt_s(&mut self, d: Reg, n: Reg) {
        self.double(n, false);
        self.out.simd(0xEF);
        self.cut();
        self.out.simd(DEMOTE);
        self.keep(d);
    }

    fn two_numbers(&mut self, code: u32, d: Reg, n: Reg, m: Reg) {
        self.vector(n);
        self.vector(m);
        self.out.simd(code);
        self.keep(d);
    }

    /// Among two zeros, the one without a sign is the larger one.
    pub fn fmax(&mut self, d: Reg, n: Reg, m: Reg) {
        self.two_numbers(0xE9, d, n, m);
    }

    pub fn fmin(&mut self, d: Reg, n: Reg, m: Reg) {
        self.two_numbers(0xE8, d, n, m);
    }

    pub fn fmax_s(&mut self, d: Reg, n: Reg, m: Reg) {
        self.fmax(d, n, m);
    }

    pub fn fmin_s(&mut self, d: Reg, n: Reg, m: Reg) {
        self.fmin(d, n, m);
    }

    fn one(&mut self, code: u32, d: Reg, n: Reg) {
        self.vector(n);
        self.out.simd(code);
        self.keep(d);
    }

    pub fn fabs(&mut self, d: Reg, n: Reg) {
        self.one(0xE0, d, n);
    }

    pub fn fabs_s(&mut self, d: Reg, n: Reg) {
        self.fabs(d, n);
    }

    pub fn fneg_s(&mut self, d: Reg, n: Reg) {
        self.one(0xE1, d, n);
    }

    /// Integers in double precision, cut, are never out of range.
    pub fn scvtf(&mut self, d: Reg, n: Reg) {
        for upper in [false, true] {
            self.vector(n);
            if upper {
                self.vector(n);
                self.out.shuffle(words([2, 3, 2, 3]));
            }
            self.out.simd(0xFE);
            self.cut();
            self.out.simd(DEMOTE);
        }
        self.out.shuffle(words([0, 1, 4, 5]));
        self.keep(d);
    }

    pub fn scvtf_s(&mut self, d: Reg, n: Reg) {
        self.vector(n);
        self.out.simd(0xFE);
        self.cut();
        self.out.simd(DEMOTE);
        self.keep(d);
    }

    fn times(&mut self, d: Reg, n: Reg, by: i32) {
        self.vector(n);
        self.out.vector([2f32.powi(by).to_bits(); 4]);
        self.out.simd(0xE6);
        self.keep(d);
    }

    /// Integers to numbers, divided by two to the power of `by`; and back.
    pub fn scvtf_by(&mut self, d: Reg, n: Reg, by: u32) {
        self.scvtf(d, n);
        self.times(d, d, -(by as i32));
    }

    pub fn fcvtzs(&mut self, d: Reg, n: Reg) {
        self.one(0xF8, d, n);
    }

    pub fn fcvtzs_s(&mut self, d: Reg, n: Reg) {
        self.fcvtzs(d, n);
    }

    pub fn fcvtzs_by(&mut self, d: Reg, n: Reg, by: u32) {
        self.times(d, n, by as i32);
        self.fcvtzs(d, d);
    }

    pub fn fcmp(&mut self, n: Reg, m: Reg) {
        for reg in [n, m] {
            self.vector(reg);
            self.out.lane(0x1F, 0);
        }
        self.keep_compared(Kind::F32);
    }

    pub fn fcmp_zero(&mut self, n: Reg) {
        self.vector(n);
        self.out.lane(0x1F, 0);
        self.out.ops(&[0x43, 0, 0, 0, 0]);
        self.keep_compared(Kind::F32);
    }

    pub fn fcmeq_zero(&mut self, d: Reg, n: Reg) {
        self.vector(n);
        self.out.vector([0; 4]);
        self.out.simd(0x41);
        self.keep(d);
    }

    // ---- flags ----

    /// Four bits, x highest, from the words with a sign.
    pub fn signs(&mut self, to: Reg, from: Reg, _: Reg) {
        self.vector(from);
        self.vector(from);
        self.out.shuffle(words([3, 2, 1, 0]));
        self.out.simd(0xA4);
        self.put32(to);
    }

    /// The same from the words that are zero; `spare` is used.
    pub fn zeros(&mut self, to: Reg, from: Reg, spare: Reg) {
        self.fcmeq_zero(spare, from);
        self.signs(to, spare, spare);
    }

    /// Whether any word has a sign.
    pub fn any_sign(&mut self, to: Reg, from: Reg, _: Reg) {
        self.vector(from);
        self.out.simd(0xA4);
        self.out.i32(0);
        self.out.op(0x47);
        self.put32(to);
    }

    /// Two bits for each of x, y and z: larger than the last word of `limit` without its
    /// sign, and smaller than that word's negative. Vector registers 1 to 3 are used;
    /// `limit` may be the first of them.
    pub fn outside(&mut self, to: Reg, s: Reg, limit: Reg) {
        self.dup(V1, limit, 3);
        self.fabs(V1, V1);
        self.two_numbers(F32_LT, V2, V1, s);
        self.fneg_s(V1, V1);
        self.two_numbers(F32_LT, V3, s, V1);
        self.zip1(Lanes::Words, V1, V2, V3);
        self.zip2(Lanes::Words, V2, V2, V3);
        self.narrow_words(V1, V1, V2);
        self.vector(V1);
        self.narrow_to_bits();
        self.out.i32(0x3F);
        self.out.op(0x71);
        self.put32(to);
    }
}
