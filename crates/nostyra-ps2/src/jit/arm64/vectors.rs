//! The instructions with vectors that have a form of their own, and what takes several of
//! them; see `asm`.

use super::asm::Asm;
use super::stubs::WEIGHTS_AT;
use super::unit_stubs::CLIP_WEIGHTS_AT;
use crate::jit::translate::names::{Cond, Lanes, Reg, SP, ZR};
use crate::jit::translate::vectors::{HIGHEST, LOWEST};

#[allow(dead_code)]
impl Asm {
    /// Shifts by a constant: to the left, to the right with zeros or with the sign.
    pub fn shl(&mut self, lanes: Lanes, d: Reg, n: Reg, by: u32) {
        let size = 8 << lanes as u32;
        self.put(0x4F00_5400 | (size + by) << 16 | n << 5 | d);
    }

    pub fn ushr(&mut self, lanes: Lanes, d: Reg, n: Reg, by: u32) {
        let size = 8 << lanes as u32;
        self.put(0x6F00_0400 | (size * 2 - by) << 16 | n << 5 | d);
    }

    pub fn sshr(&mut self, lanes: Lanes, d: Reg, n: Reg, by: u32) {
        let size = 8 << lanes as u32;
        self.put(0x4F00_0400 | (size * 2 - by) << 16 | n << 5 | d);
    }

    pub fn sqabs(&mut self, lanes: Lanes, d: Reg, n: Reg) {
        self.put(0x4E20_7800 | (lanes as u32) << 22 | n << 5 | d);
    }

    /// Integers to numbers, divided by two to the power of `by`; and back.
    pub fn scvtf_by(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0x4F00_E400 | (64 - by) << 16 | n << 5 | d);
    }

    pub fn fcvtzs_by(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0x4F00_FC00 | (64 - by) << 16 | n << 5 | d);
    }

    /// Word `i` of `n` into all words.
    pub fn dup(&mut self, d: Reg, n: Reg, i: u32) {
        self.put(0x4E04_0400 | i << 19 | n << 5 | d);
    }

    /// Word `j` of `n` into word `i` of `d`.
    pub fn ins(&mut self, d: Reg, i: u32, n: Reg, j: u32) {
        self.put(0x6E04_0400 | i << 19 | j << 13 | n << 5 | d);
    }

    pub fn ins_w(&mut self, d: Reg, i: u32, n: Reg) {
        self.put(0x4E04_1C00 | i << 19 | n << 5 | d);
    }

    pub fn umov(&mut self, d: Reg, n: Reg, i: u32) {
        self.put(0x0E04_3C00 | i << 19 | n << 5 | d);
    }

    pub fn ins_x(&mut self, d: Reg, i: u32, n: Reg) {
        self.put(0x4E08_1C00 | i << 20 | n << 5 | d);
    }

    /// Half `j` of `n` into half `i` of `d`.
    pub fn ins_d(&mut self, d: Reg, i: u32, n: Reg, j: u32) {
        self.put(0x6E08_0400 | i << 20 | j << 14 | n << 5 | d);
    }

    /// Sixteen bytes from byte `from` of `n` on, continued by `m`.
    pub fn ext(&mut self, d: Reg, n: Reg, m: Reg, from: u32) {
        self.put(0x6E00_0000 | m << 16 | from << 11 | n << 5 | d);
    }

    /// The four halves of each part turned around.
    pub fn rev_halves(&mut self, d: Reg, n: Reg) {
        self.put(0x4E60_0800 | n << 5 | d);
    }

    /// The words of both, held to 16 bits with a sign.
    pub fn narrow_words(&mut self, d: Reg, low: Reg, high: Reg) {
        self.put(0x0E61_4800 | low << 5 | d);
        self.put(0x4E61_4800 | high << 5 | d);
    }

    /// Sixteen bytes from byte `by` on of `low` and `high` side by side. Vector registers 0
    /// to 3 and register 0 are used.
    pub fn funnel(&mut self, d: Reg, low: Reg, high: Reg, by: Reg) {
        // The places 0 to 15, moved on by that number.
        self.set_x(0, 0x0706_0504_0302_0100);
        self.ins_x(3, 0, 0);
        self.set_x(0, 0x0F0E_0D0C_0B0A_0908);
        self.ins_x(3, 1, 0);
        self.put(0x4E01_0C00 | by << 5);
        self.vadd(Lanes::Bytes, 3, 3, 0);
        self.mov_q(1, low);
        self.mov_q(2, high);
        self.tbl_two(d, 1, 3);
    }

    /// Four bits, x highest, from the words of `from` that are all ones; vector register 2
    /// is used.
    pub fn four_bits(&mut self, to: Reg, from: Reg) {
        self.ldr_q(2, SP, WEIGHTS_AT);
        self.and_q(2, 2, from);
        self.addv(2, 2);
        self.fmov_w_s(to, 2);
    }

    /// The same from the words with a sign, and from those that are zero; `spare` is used
    /// as well.
    pub fn signs(&mut self, to: Reg, from: Reg, spare: Reg) {
        self.sshr(Lanes::Words, spare, from, 31);
        self.four_bits(to, spare);
    }

    pub fn zeros(&mut self, to: Reg, from: Reg, spare: Reg) {
        self.fcmeq_zero(spare, from);
        self.four_bits(to, spare);
    }

    /// Whether any word has a sign.
    pub fn any_sign(&mut self, to: Reg, from: Reg, spare: Reg) {
        self.sshr(Lanes::Words, spare, from, 31);
        self.addv(spare, spare);
        self.fmov_w_s(to, spare);
        self.cmp_const(to, 0, ZR);
        self.cset(to, Cond::Ne);
    }

    /// Two bits for each of x, y and z: larger than the last word of `limit` without its
    /// sign, and smaller than that word's negative. Vector registers 1 to 3 are used;
    /// `limit` may be the first of them.
    pub fn outside(&mut self, to: Reg, s: Reg, limit: Reg) {
        self.dup(1, limit, 3);
        self.fabs(1, 1);
        self.fcmgt(2, s, 1);
        self.neg_words(1, 1);
        self.fcmgt(3, 1, s);
        self.ldr_q(1, SP, CLIP_WEIGHTS_AT);
        self.and_q(2, 2, 1);
        self.and_q(3, 3, 1);
        self.shl(Lanes::Words, 3, 3, 1);
        self.orr_q(2, 2, 3);
        self.addv(2, 2);
        self.fmov_w_s(to, 2);
    }

    /// All words of `n` times word `i` of `m`.
    pub fn fmul_one(&mut self, d: Reg, n: Reg, m: Reg, i: u32) {
        self.put(0x4F80_9000 | (i & 1) << 21 | (i >> 1) << 11 | m << 16 | n << 5 | d);
    }

    /// Numbers with the highest exponent become the largest ones. Those with the lowest
    /// one are zeros to every calculation as they are.
    pub fn hold(&mut self, to: Reg, from: Reg) {
        self.smin(Lanes::Words, to, from, HIGHEST);
        self.umin(Lanes::Words, to, to, LOWEST);
    }
}
