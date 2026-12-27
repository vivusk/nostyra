//! The flags that the main processor's vector instructions leave behind. What only stays
//! until the next one is made once, for the last one of a block.

use std::mem::offset_of;

use super::block::Translator;
use super::calculate::{only_calculated, Result};
use super::integers::{FLAG_LAST, FLAG_SIGNS, FLAG_ZEROS};
use super::names::{Cond, ZR};
use super::names::{AT, UNIT};
use super::vectors::{V0, V2};
use crate::vu::Registers;

#[derive(Clone, Default)]
pub struct Flags {
    /// Something was calculated since they were made.
    begun: bool,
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
        asm.signs(0, last, V0);
        asm.zeros(1, last, V0);
        // mac
        asm.orr_x_shifted(AT, 1, 0, 4);
        asm.str(AT, UNIT, offset_of!(Registers, mac));
        // The two bits of now.
        asm.cmp_const(1, 0, ZR);
        asm.cset(1, Cond::Ne);
        asm.cmp_const(0, 0, ZR);
        asm.cset(0, Cond::Ne);
        asm.orr_x_shifted(1, 1, 0, 1);
        asm.ldr(AT, UNIT, offset_of!(Registers, status));
        asm.bfi(AT, 1, 0, 2);
        // The two that stay.
        let signs = regs.read(asm, FLAG_SIGNS);
        let zeros = regs.read(asm, FLAG_ZEROS);
        // Words that are all ones have a sign as well.
        for (from, bit) in [(zeros, 6), (signs, 7)] {
            asm.any_sign(0, from, V0);
            asm.orr_x_shifted(AT, AT, 0, bit);
        }
        asm.str(AT, UNIT, offset_of!(Registers, status));
        for key in [FLAG_LAST, FLAG_SIGNS, FLAG_ZEROS] {
            regs.drop(key);
        }
        self.regs.unpin();
    }
}
