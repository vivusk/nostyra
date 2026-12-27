//! Floating-point and paired-single instructions. Vector register 0 takes results, 1 is
//! spare.
//!
//! Where several operands are no numbers, or none is but the result, each kind of machine
//! has its own rule for what comes out. The interpreter follows one rule everywhere, and
//! so it runs every calculation again that gives no number.

use std::mem::offset_of;

use super::arithmetic::{Alu, Shift};
use super::asm::{Cond, Hole, Place, RAX, RCX};
use super::conditions::condition;
use super::stubs::{field, Constants, AT, VALUE};
use super::translate::Translator;
use super::vector::{NOT_ABOVE, NO_NUMBER};
use crate::cpu::Cpu;
use crate::interp::Op;
use crate::jit::regs::Reg;

/// Registers of the console that a calculation uses, with their places.
type Used = Vec<(usize, Reg)>;

impl Translator<'_> {
    pub(super) fn floating(&mut self, code: u32) {
        let op = &Op(code);
        match code >> 26 {
            4 => self.paired(op),
            31 => {
                let kind = code >> 1 & 0x3FF;
                self.indexed(op);
                if kind == 983 {
                    let s = self.float(op.d(), true, false);
                    self.asm.word_of(VALUE, s);
                    return self.store_value(2);
                }
                self.access_float(op, (32 + (kind >> 5)) & !1, kind & 32 != 0);
            }
            48..=55 => {
                self.displaced(op, op.simm());
                self.access_float(op, code >> 26 & !1, code >> 26 & 1 != 0);
            }
            56 | 57 | 60 | 61 => {
                let offset = ((code << 20) as i32 >> 20) as u32;
                self.displaced(op, offset);
                let format = (code >> 12 & 7) as usize;
                let (write, update) = (code >> 26 >= 60, code >> 26 & 1 != 0);
                self.quantized(op, write, code & 0x8000 != 0, format, update);
            }
            59 => self.scalar(op, true),
            63 => self.scalar(op, false),
            _ => self.interpret_branch(code, false),
        }
    }

    /// A load or store of one number at the address in `AT`.
    fn access_float(&mut self, op: &Op, kind: u32, update: bool) {
        let a = update.then(|| self.change(op.a()));
        match kind {
            48 => {
                let d = self.float(op.d(), false, true);
                self.load_value(2);
                self.asm.movd(0, VALUE);
                self.asm.cvtss2sd(0, 0, 0);
                self.asm.movddup(d, 0);
            }
            50 => {
                let d = self.float(op.d(), true, true);
                self.load_value(3);
                self.asm.insert_first(d, VALUE);
            }
            52 => {
                let s = self.float(op.d(), true, false);
                self.single_bits(s);
                self.store_value(2);
            }
            _ => {
                let s = self.float(op.d(), true, false);
                self.asm.double_of(VALUE, s);
                self.store_value(3);
            }
        }
        if let Some(a) = a {
            self.asm.mov(a, AT);
        }
    }

    fn constant(&self, place: impl Fn(&Constants) -> usize) -> Place {
        Place::Code(place(&self.stubs.constants))
    }

    fn compare(&mut self, op: &Op, second: bool) {
        let (mut a, mut b) = (
            self.float(op.a(), true, false),
            self.float(op.b(), true, false),
        );
        if second {
            self.asm.unpckhpd(0, a, a);
            self.asm.unpckhpd(1, b, b);
            (a, b) = (0, 1);
        }
        let asm = &mut self.asm;
        asm.ucomisd(a, b);
        // Without order all the flags are set, so that case comes last.
        asm.set(RAX, 2);
        for (cond, bit) in [(Cond::Above, 4), (Cond::Below, 8), (Cond::Parity, 1)] {
            asm.set(RCX, bit);
            asm.mov_if(cond, RAX, RCX);
        }
        asm.store(0, condition(op.d() >> 2), RAX);
        let status = field(offset_of!(Cpu, fpscr));
        asm.mov(RCX, status);
        asm.alu_const(Alu::And, RCX, !0xF000);
        asm.shift_const(Shift::Left, RAX, 12);
        asm.alu(Alu::Or, RCX, RAX);
        asm.store(2, status, RCX);
    }

    /// The end of a calculation: if it gave no number, the interpreter does it again. What
    /// it uses are registers `used`; `d` takes the result.
    fn settle(&mut self, hole: Hole, op: &Op, used: Used, d: Reg) {
        let mut gives = used;
        // The half that stays must be in memory, too.
        gives.push((op.d(), d));
        let takes = vec![(op.d(), d)];
        self.lend_if(vec![hole], op.0, (vec![], gives), (vec![], takes));
    }

    /// The operands a, b and c that a calculation has; 0 for the others.
    fn operands(&mut self, op: &Op, has: [bool; 3]) -> ([Reg; 3], Used) {
        let mut used = Vec::new();
        let regs = [0, 1, 2].map(|i| {
            if !has[i] {
                return 0;
            }
            let number = [op.a(), op.b(), op.c()][i];
            let reg = self.float(number, true, false);
            used.push((number, reg));
            reg
        });
        (regs, used)
    }

    /// Opcodes 59 (`single`) and 63.
    fn scalar(&mut self, op: &Op, single: bool) {
        if op.rc() {
            return self.interpret(op.0);
        }
        let short = op.0 >> 1 & 31;
        match short {
            18 | 20 | 21 | 25 | 28..=31 => {}
            24 if single => {}
            23 | 26 if !single => {}
            _ if single => return self.interpret_branch(op.0, false),
            _ => return self.scalar_long(op),
        }
        let has = [
            !matches!(short, 24 | 26),
            short != 25,
            matches!(short, 23 | 25 | 28..=31),
        ];
        let ([a, b, c], used) = self.operands(op, has);
        let d = self.float(op.d(), !single, true);
        let (one, sign) = (self.constant(|c| c.one), self.constant(|c| c.sign));
        let asm = &mut self.asm;
        match short {
            18 => asm.divsd(0, a, b),
            20 => asm.subsd(0, a, b),
            21 => asm.addsd(0, a, b),
            23 => {
                // 0 is not above a.
                asm.xorpd(1, 1, 1);
                asm.compare_sd(1, 1, a, NOT_ABOVE);
                asm.choose_pd(0, b, c, 1);
                return asm.first_and_second(d, 0, d);
            }
            24 => {
                asm.load_double(1, one);
                asm.divsd(0, 1, b);
            }
            25 => asm.mulsd(0, a, c),
            26 => {
                asm.sqrtsd(0, b, b);
                asm.load_double(1, one);
                asm.divsd(0, 1, 0);
            }
            28 | 30 => {
                asm.mov_pair(0, b);
                asm.fmsub_sd(0, a, c);
            }
            _ => {
                asm.mov_pair(0, b);
                asm.fmadd_sd(0, a, c);
            }
        }
        asm.ucomisd(0, 0);
        let hole = asm.jump_if(Cond::Parity);
        if short >= 30 {
            asm.xorpd(0, 0, sign);
        }
        if single {
            asm.cvtsd2ss(0, 0, 0);
            asm.cvtss2sd(0, 0, 0);
            asm.movddup(d, 0);
        } else {
            asm.first_and_second(d, 0, d);
        }
        self.settle(hole, op, used, d);
    }

    fn scalar_long(&mut self, op: &Op) {
        let long = op.0 >> 1 & 0x3FF;
        match long {
            0 | 32 => self.compare(op, false),
            12 => {
                let b = self.float(op.b(), true, false);
                let d = self.float(op.d(), false, true);
                self.asm.cvtsd2ss(0, b, b);
                self.asm.cvtss2sd(0, 0, 0);
                self.asm.movddup(d, 0);
            }
            15 => {
                let b = self.float(op.b(), true, false);
                let d = self.float(op.d(), true, true);
                let (largest, high) = (self.constant(|c| c.largest), self.constant(|c| c.integer));
                // Too low and no number both give the lowest integer, as they should. Of
                // the two operands, the second comes out if either is no number.
                self.asm.load_double(0, largest);
                self.asm.minsd(0, 0, b);
                self.asm.cvttsd2si(VALUE, 0);
                self.asm.movd(0, VALUE);
                self.asm.orpd(0, 0, high);
                self.asm.first_and_second(d, 0, d);
            }
            40 | 72 | 136 | 264 => {
                let b = self.float(op.b(), true, false);
                let d = self.float(op.d(), true, true);
                self.signs(0, b, long);
                self.asm.first_and_second(d, 0, d);
            }
            _ => self.interpret_branch(op.0, false),
        }
    }

    /// Moves that only touch the sign.
    fn signs(&mut self, d: Reg, b: Reg, kind: u32) {
        let (sign, others) = (self.constant(|c| c.sign), self.constant(|c| c.all_but_sign));
        match kind {
            40 => self.asm.xorpd(d, b, sign),
            136 => self.asm.orpd(d, b, sign),
            264 => self.asm.andpd(d, b, others),
            _ => self.asm.mov_pair(d, b),
        }
    }

    fn paired(&mut self, op: &Op) {
        let (short, long) = (op.0 >> 1 & 31, op.0 >> 1 & 0x3FF);
        if short == 6 || short == 7 {
            self.indexed(op);
            let format = (op.0 >> 7 & 7) as usize;
            let (one, update) = (op.0 & 0x400 != 0, op.0 & 0x40 != 0);
            return self.quantized(op, short == 7, one, format, update);
        }
        if op.rc() || long == 1014 {
            return self.interpret(op.0);
        }
        match long {
            0 | 32 => return self.compare(op, false),
            64 | 96 => return self.compare(op, true),
            40 | 72 | 136 | 264 => {
                let b = self.float(op.b(), true, false);
                let d = self.float(op.d(), false, true);
                return self.signs(d, b, long);
            }
            528 | 560 | 592 | 624 => {
                let ([a, b, _], _) = self.operands(op, [true, true, false]);
                let d = self.float(op.d(), false, true);
                // Which of a and b: neither second, b's, a's, both.
                let which = [0b00, 0b10, 0b01, 0b11][(long - 528) as usize / 32];
                return self.asm.shufpd(d, a, b, which);
            }
            _ => {}
        }
        match short {
            10 | 11 => self.sum(op, short == 10),
            12..=15 | 18 | 20 | 21 | 23..=26 | 28..=31 => self.both(op, short),
            _ => self.interpret_branch(op.0, false),
        }
    }

    /// The first of a plus the second of b, beside a number of c.
    fn sum(&mut self, op: &Op, first: bool) {
        let ([a, b, c], used) = self.operands(op, [true; 3]);
        let d = self.float(op.d(), false, true);
        let asm = &mut self.asm;
        asm.unpckhpd(0, b, b);
        asm.addsd(0, a, 0);
        asm.ucomisd(0, 0);
        let hole = asm.jump_if(Cond::Parity);
        asm.cvtsd2ss(0, 0, 0);
        asm.cvtss2sd(0, 0, 0);
        if first {
            asm.first_and_second(d, 0, c);
        } else {
            asm.unpcklpd(d, c, 0);
        }
        self.settle(hole, op, used, d);
    }

    /// The same calculation with both numbers.
    fn both(&mut self, op: &Op, short: u32) {
        let has = [
            !matches!(short, 24 | 26),
            !matches!(short, 12 | 13 | 25),
            !matches!(short, 18 | 20 | 21 | 24 | 26),
        ];
        let ([a, b, c], used) = self.operands(op, has);
        let d = self.float(op.d(), false, true);
        let (one, sign) = (self.constant(|c| c.one), self.constant(|c| c.sign));
        let asm = &mut self.asm;
        // One number of c for both.
        let mut factor = c;
        if matches!(short, 12..=15) {
            factor = 1;
            if short & 1 == 0 {
                asm.movddup(1, c);
            } else {
                asm.unpckhpd(1, c, c);
            }
        }
        match short {
            12 | 13 | 25 => asm.mulpd(0, a, factor),
            18 => asm.divpd(0, a, b),
            20 => asm.subpd(0, a, b),
            21 => asm.addpd(0, a, b),
            23 => {
                asm.xorpd(1, 1, 1);
                asm.compare_pd(1, 1, a, NOT_ABOVE);
                return asm.choose_pd(d, b, c, 1);
            }
            24 => {
                asm.load_pair(1, one);
                asm.divpd(0, 1, b);
            }
            26 => {
                asm.sqrtpd(0, b);
                asm.load_pair(1, one);
                asm.divpd(0, 1, 0);
            }
            28 | 30 => {
                asm.mov_pair(0, b);
                asm.fmsub_pd(0, a, c);
            }
            _ => {
                asm.mov_pair(0, b);
                asm.fmadd_pd(0, a, factor);
            }
        }
        asm.compare_pd(1, 0, 0, NO_NUMBER);
        asm.testpd(1, 1);
        let hole = asm.jump_if(Cond::NotEqual);
        if short >= 30 {
            asm.xorpd(0, 0, sign);
        }
        asm.cvtpd2ps(0, 0);
        asm.cvtps2pd(d, 0);
        self.settle(hole, op, used, d);
    }
}
