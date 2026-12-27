//! The instructions with vectors that calculate with numbers, and make flags of them; see
//! `asm`.

use super::asm::Asm;
use super::constants::{at, power, x, ABSOLUTE, SIGNS, TOO_LARGE};
use super::packed::{EQUAL, LESS, NOT_LESS};
use super::registers::{X_OTHER, X_SPARE};
use super::writer::{Alu, Hard, Test};
use crate::jit::translate::names::Reg;
use crate::jit::translate::vectors::{V1, V2, V3};

macro_rules! same {
    ($($name:ident $as:ident)*) => {
        $(pub fn $name(&mut self, d: Reg, n: Reg, m: Reg) {
            self.out.$as(x(d), x(n), at(m));
        })*
    };
}

impl Asm {
    // ---- numbers ----

    same! {
        fadd addps fsub subps fmul mulps
        fadd_s addss fsub_s subss fmul_s mulss fdiv_s divss
    }

    /// All words of `n` times word `i` of `m`.
    pub fn fmul_one(&mut self, d: Reg, n: Reg, m: Reg, i: u32) {
        self.out.permilps(X_SPARE, at(m), i * 0x55);
        self.out.mulps(x(d), x(n), X_SPARE);
    }

    pub fn fsqrt_s(&mut self, d: Reg, n: Reg) {
        self.out.sqrtss(x(d), x(n), x(n));
    }

    /// Among two zeros the processor takes the second operand: both ways round, the one
    /// without a sign wins here, and the one with it below.
    pub fn fmax(&mut self, d: Reg, n: Reg, m: Reg) {
        self.out.maxps(X_SPARE, x(n), x(m));
        self.out.maxps(X_OTHER, x(m), x(n));
        self.out.andps(x(d), X_SPARE, X_OTHER);
    }

    pub fn fmin(&mut self, d: Reg, n: Reg, m: Reg) {
        self.out.minps(X_SPARE, x(n), x(m));
        self.out.minps(X_OTHER, x(m), x(n));
        self.out.orps(x(d), X_SPARE, X_OTHER);
    }

    pub fn fmax_s(&mut self, d: Reg, n: Reg, m: Reg) {
        self.fmax(d, n, m);
    }

    pub fn fmin_s(&mut self, d: Reg, n: Reg, m: Reg) {
        self.fmin(d, n, m);
    }

    pub fn fabs(&mut self, d: Reg, n: Reg) {
        self.out.andps(x(d), x(n), ABSOLUTE);
    }

    pub fn fabs_s(&mut self, d: Reg, n: Reg) {
        self.fabs(d, n);
    }

    pub fn fneg_s(&mut self, d: Reg, n: Reg) {
        self.out.xorps(x(d), x(n), SIGNS);
    }

    pub fn scvtf(&mut self, d: Reg, n: Reg) {
        self.out.cvtdq2ps(x(d), at(n));
    }

    pub fn scvtf_s(&mut self, d: Reg, n: Reg) {
        self.scvtf(d, n);
    }

    /// Integers to numbers, divided by two to the power of `by`; and back.
    pub fn scvtf_by(&mut self, d: Reg, n: Reg, by: u32) {
        self.scvtf(d, n);
        self.out.mulps(x(d), x(d), power(by, true));
    }

    pub fn fcvtzs(&mut self, d: Reg, n: Reg) {
        self.cut_to_integers(x(d), x(n));
    }

    pub fn fcvtzs_s(&mut self, d: Reg, n: Reg) {
        self.fcvtzs(d, n);
    }

    pub fn fcvtzs_by(&mut self, d: Reg, n: Reg, by: u32) {
        self.out.mulps(X_OTHER, x(n), power(by, false));
        self.cut_to_integers(x(d), X_OTHER);
    }

    /// What does not fit becomes the lowest integer; turned around where it was too large.
    fn cut_to_integers(&mut self, d: Hard, n: Hard) {
        self.out.cmpps(X_SPARE, n, TOO_LARGE, NOT_LESS);
        self.out.cvttps2dq(d, n);
        self.out.pxor(d, d, X_SPARE);
    }

    pub fn fcmp(&mut self, n: Reg, m: Reg) {
        self.numbers = true;
        self.out.ucomiss(x(n), at(m));
    }

    pub fn fcmp_zero(&mut self, n: Reg) {
        self.numbers = true;
        self.out.xorps(X_SPARE, X_SPARE, X_SPARE);
        self.out.ucomiss(x(n), X_SPARE);
    }

    pub fn fcmeq_zero(&mut self, d: Reg, n: Reg) {
        self.out.xorps(X_SPARE, X_SPARE, X_SPARE);
        self.out.cmpps(x(d), X_SPARE, at(n), EQUAL);
    }

    // ---- flags ----

    /// Four bits, x highest, from the words with a sign; `spare` is used.
    pub fn signs(&mut self, to: Reg, from: Reg, spare: Reg) {
        self.out.permilps(x(spare), at(from), 0x1B);
        let hard = self.goal(to);
        self.out.movmskps(hard, x(spare));
        self.finish(to, hard);
    }

    /// The same from the words that are zero.
    pub fn zeros(&mut self, to: Reg, from: Reg, spare: Reg) {
        self.fcmeq_zero(spare, from);
        self.signs(to, spare, spare);
    }

    /// Whether any word has a sign.
    pub fn any_sign(&mut self, to: Reg, from: Reg, _: Reg) {
        let hard = self.goal(to);
        self.out.movmskps(hard, x(from));
        self.out.test(false, hard);
        self.out.set_if(Test::NotEqual, hard);
        self.finish(to, hard);
    }

    /// Two bits for each of x, y and z: larger than the last word of `limit` without its
    /// sign, and smaller than that word's negative. Vector registers 1 to 3 are used;
    /// `limit` may be the first of them.
    pub fn outside(&mut self, to: Reg, s: Reg, limit: Reg) {
        let hard = self.goal(to);
        let s = x(s);
        let out = &mut self.out;
        out.permilps(x(V1), at(limit), 0xFF);
        out.andps(x(V1), x(V1), ABSOLUTE);
        out.cmpps(x(V2), x(V1), s, LESS);
        out.xorps(x(V1), x(V1), SIGNS);
        out.cmpps(x(V3), s, x(V1), LESS);
        // Both by turns, then a byte for each.
        out.punpckldq(x(V1), x(V2), x(V3));
        out.punpckhdq(x(V2), x(V2), x(V3));
        out.packssdw(x(V1), x(V1), x(V2));
        out.packsswb(x(V1), x(V1), x(V1));
        out.pmovmskb(hard, x(V1));
        out.alu_const(Alu::And, false, hard, 0x3F);
        self.finish(to, hard);
    }
}
