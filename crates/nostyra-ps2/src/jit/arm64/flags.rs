//! The flags that the main processor's vector instructions leave behind. What only stays
//! until the next one is made once, for the last one of a block.

use std::mem::offset_of;

use super::asm::{Asm, Cond, Lanes::Words, Reg, SP, ZR};
use super::block::Translator;
use super::calculate::{only_calculated, Result};
use super::integers::{FLAG_LAST, FLAG_SIGNS, FLAG_ZEROS, UNIT};
use super::stubs::WEIGHTS_AT;
use super::vectors::{V0, V1, V2};
use crate::vu::Registers;

#[derive(Clone, Default)]
pub struct Flags {
    /// Something was calculated since they were made.
    begun: bool,
}

/// Four bits, x highest, from the words of `from` that are all ones; V2 is used.
pub fn four_bits(asm: &mut Asm, to: Reg, from: Reg, weights: usize) {
    asm.ldr_q(V2, SP, weights);
    asm.and_q(V2, V2, from);
    asm.addv(V2, V2);
    asm.fmov_w_s(to, V2);
}

impl Translator<'_> {
    pub fn note_flags(&mut self, result: &Result) {
        let asm = &mut self.asm;
        let from = only_calculated(asm, result);
        let regs = &mut self.regs.vectors;
        asm.fcmeq_zero(V2, from);
        if self.flags.begun {
            let signs = regs.change(asm, FLAG_SIGNS);
            asm.orr_q(signs, signs, from);
            let zeros = regs.change(asm, FLAG_ZEROS);
            asm.orr_q(zeros, zeros, V2);
        } else {
            let signs = regs.write(asm, FLAG_SIGNS, 0);
            asm.mov_q(signs, from);
            let zeros = regs.write(asm, FLAG_ZEROS, 0);
            asm.mov_q(zeros, V2);
        }
        let last = regs.write(asm, FLAG_LAST, 0);
        asm.mov_q(last, from);
        self.flags.begun = true;
    }

    /// Brings the registers for flags up to date.
    pub fn end_flags(&mut self) {
        if !self.flags.begun {
            return;
        }
        self.flags.begun = false;
        self.regs.unpin();
        let asm = &mut self.asm;
        let regs = &mut self.regs.vectors;
        let last = regs.read(asm, FLAG_LAST);
        asm.sshr(Words, V0, last, 31);
        four_bits(asm, 0, V0, WEIGHTS_AT);
        asm.fcmeq_zero(V0, last);
        four_bits(asm, 1, V0, WEIGHTS_AT);
        // mac
        asm.orr_x_shifted(16, 1, 0, 4);
        asm.str(16, UNIT, offset_of!(Registers, mac));
        // The two bits of now.
        asm.cmp_const(1, 0, ZR);
        asm.cset(1, Cond::Ne);
        asm.cmp_const(0, 0, ZR);
        asm.cset(0, Cond::Ne);
        asm.orr_x_shifted(1, 1, 0, 1);
        asm.ldr(16, UNIT, offset_of!(Registers, status));
        asm.bfi(16, 1, 0, 2);
        // The two that stay.
        let signs = regs.read(asm, FLAG_SIGNS);
        let zeros = regs.read(asm, FLAG_ZEROS);
        asm.sshr(Words, V0, signs, 31);
        asm.addv(V0, V0);
        asm.addv(V1, zeros);
        for (from, bit) in [(V1, 6), (V0, 7)] {
            asm.fmov_w_s(0, from);
            asm.cmp_const(0, 0, ZR);
            asm.cset(0, Cond::Ne);
            asm.orr_x_shifted(16, 16, 0, bit);
        }
        asm.str(16, UNIT, offset_of!(Registers, status));
        for key in [FLAG_LAST, FLAG_SIGNS, FLAG_ZEROS] {
            regs.drop(key);
        }
        self.regs.unpin();
    }
}
