//! Floating-point and paired-single instructions.

use std::mem::offset_of;

use super::asm::{Cond, Reg, ZR};
use super::stubs::{AT, CPU, RAM, VALUE};
use super::translate::{Compared, Holds, Translator};
use crate::cpu::Cpu;
use crate::interp::Op;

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
                    self.asm.fmov_x_d(VALUE, s);
                    self.asm.rev(VALUE, VALUE);
                    let hole = self.check();
                    self.asm.str_at(VALUE, RAM, 0);
                    return self.slow(hole, true, 2, Holds::Value);
                }
                self.access_float(op, 32 + (kind >> 5) & !1, kind & 32 != 0);
            }
            48..=55 => {
                self.displaced(op, op.simm());
                self.access_float(op, code >> 26 & !1, code >> 26 & 1 != 0);
            }
            56 | 57 | 60 | 61 => {
                let offset = ((code << 20) as i32 >> 20) as u32;
                self.displaced(op, offset);
                let format = (code >> 12 & 7) as usize;
                self.quantized(
                    op,
                    code >> 26 >= 60,
                    code & 0x8000 != 0,
                    format,
                    code >> 26 & 1 != 0,
                );
            }
            59 => self.scalar(op, true),
            63 => self.scalar(op, false),
            _ => self.interpret(code),
        }
    }

    /// A load or store of one number at the address in `AT`.
    fn access_float(&mut self, op: &Op, kind: u32, update: bool) {
        let a = if update { self.change(op.a()) } else { 0 };
        match kind {
            48 => {
                let d = self.float(op.d(), false, true);
                let hole = self.check();
                self.asm.ldr_s_at(0, RAM, 0);
                self.slow(hole, false, 2, Holds::Single(0));
                self.asm.rev32_8b(0, 0);
                self.asm.fcvt_d_s(0, 0);
                self.asm.dup_first(d, 0);
            }
            50 => {
                let d = self.float(op.d(), true, true);
                let hole = self.check();
                self.asm.ldr_d_at(0, RAM, 0);
                self.slow(hole, false, 3, Holds::Double(0));
                self.asm.rev64_8b(0, 0);
                self.asm.ins_first_first(d, 0);
            }
            52 => {
                let s = self.float(op.d(), true, false);
                self.single_bits(s);
                self.asm.rev(VALUE, VALUE);
                let hole = self.check();
                self.asm.str_at(VALUE, RAM, 0);
                self.slow(hole, true, 2, Holds::Value);
            }
            _ => {
                let s = self.float(op.d(), true, false);
                self.asm.rev64_8b(0, s);
                let hole = self.check();
                self.asm.str_d_at(0, RAM, 0);
                self.slow(hole, true, 3, Holds::Double(0));
            }
        }
        if update {
            self.asm.mov(a, AT);
        }
    }

    /// The first number of `s` as `stfs` stores it, into `VALUE`: a number that is a
    /// single already just changes its form, any other loses bits without rounding.
    fn single_bits(&mut self, s: Reg) {
        self.asm.fcvt_s_d(0, s);
        self.asm.fcvt_d_s(1, 0);
        self.asm.fmov_w_s(VALUE, 0);
        self.asm.fcmp(1, s);
        let same = self.asm.b_if(Cond::Eq);
        self.asm.fmov_x_d(0, s);
        self.asm.lsr_x_const(VALUE, 0, 32);
        self.asm.and_const(VALUE, VALUE, 0xC000_0000, ZR);
        self.asm.lsr_x_const(0, 0, 29);
        self.asm.bfi(VALUE, 0, 0, 30);
        self.asm.fill_here(same);
        self.flags = None;
    }

    fn quantized(&mut self, op: &Op, write: bool, one: bool, number: usize, update: bool) {
        let register = self.console.cpu.gqr[number];
        let format = if write { register } else { register >> 16 };
        let kind = format & 7;
        let place = offset_of!(Cpu, gqr) + 4 * number;
        let a = if update { self.change(op.a()) } else { 0 };
        let d = self.float(op.d(), write, !write);
        let mut holes = Vec::new();
        if self.formats_checked >> number & 1 == 0 {
            // Translated for this format; with another the interpreter does it.
            self.asm.ldr(VALUE, CPU, place);
            self.asm.cmp_const(VALUE, register, 0);
            holes.push(self.asm.b_if(Cond::Ne));
            self.flags = None;
        }
        // Two to the power of the format's scale, the other way round for loads.
        let exponent = ((format >> 8 & 0x3F) as i32) << 26 >> 26;
        let exponent = if write { exponent } else { -exponent };
        let scale = ((127 + exponent) as u32) << 23;
        let size = match kind {
            4 | 6 => 0,
            5 | 7 => 1,
            _ => 2,
        } + usize::from(!one);
        if write {
            self.quantize(d, kind, one, scale);
            let hole = self.check();
            match size {
                0 => self.asm.strb_at(VALUE, RAM, 0),
                1 => self.asm.strh_at(VALUE, RAM, 0),
                2 => self.asm.str_at(VALUE, RAM, 0),
                _ => self.asm.str_x_at(VALUE, RAM, 0),
            }
            self.slow(hole, true, size, Holds::Value);
        } else {
            let hole = self.check();
            match size {
                0 => {
                    self.asm.ldrb_at(VALUE, RAM, 0);
                    self.slow(hole, false, 0, Holds::Value);
                    self.asm.fmov_s_w(0, VALUE);
                }
                1 => {
                    self.asm.ldr_h_at(0, RAM, 0);
                    self.slow(hole, false, 1, Holds::Single(0));
                }
                2 => {
                    self.asm.ldr_s_at(0, RAM, 0);
                    self.slow(hole, false, 2, Holds::Single(0));
                }
                _ => {
                    self.asm.ldr_d_at(0, RAM, 0);
                    self.slow(hole, false, 3, Holds::Double(0));
                }
            }
            self.unquantize(d, kind, one, scale);
        }
        if update {
            self.asm.mov(a, AT);
        }
        if !holes.is_empty() {
            self.resume_if(holes, op.0);
            self.formats_checked |= 1 << number;
        }
    }

    /// Numbers in memory's order in register 0 become a pair.
    fn unquantize(&mut self, d: Reg, kind: u32, one: bool, scale: u32) {
        let asm = &mut self.asm;
        match kind {
            4 => {
                asm.ushll_8h(0, 0);
                asm.ushll_4s(0, 0);
                asm.ucvtf_2s(0, 0);
            }
            6 => {
                asm.sshll_8h(0, 0);
                asm.sshll_4s(0, 0);
                asm.scvtf_2s(0, 0);
            }
            5 => {
                asm.rev16_8b(0, 0);
                asm.ushll_4s(0, 0);
                asm.ucvtf_2s(0, 0);
            }
            7 => {
                asm.rev16_8b(0, 0);
                asm.sshll_4s(0, 0);
                asm.scvtf_2s(0, 0);
            }
            _ => asm.rev32_8b(0, 0),
        }
        if kind >= 4 && scale != 127 << 23 {
            asm.set(VALUE, scale);
            asm.dup_2s_w(1, VALUE);
            asm.fmul_2s(0, 0, 1);
        }
        asm.fcvtl(d, 0);
        if one {
            asm.fmov_one(1);
            asm.ins_second_first(d, 1);
        }
    }

    /// A pair becomes numbers in memory's order in `VALUE`.
    fn quantize(&mut self, s: Reg, kind: u32, one: bool, scale: u32) {
        if kind < 4 {
            self.single_bits(s);
            if one {
                return self.asm.rev(VALUE, VALUE);
            }
            self.asm.dup_second(2, s);
            self.asm.mov(1, VALUE);
            self.single_bits(2);
            // The first one is the upper half before the bytes turn round.
            self.asm.put(0xAA00_8000 | 1 << 16 | VALUE << 5 | VALUE);
            return self.asm.rev_x(VALUE, VALUE);
        }
        let asm = &mut self.asm;
        asm.fcvtn(0, s);
        asm.set(VALUE, scale);
        asm.dup_2s_w(1, VALUE);
        asm.fmul_2s(0, 0, 1);
        match kind {
            4 => {
                asm.fcvtzu_2s(0, 0);
                asm.uqxtn_4h(0, 0);
                asm.uqxtn_8b(0, 0);
            }
            5 => {
                asm.fcvtzu_2s(0, 0);
                asm.uqxtn_4h(0, 0);
                asm.rev16_8b(0, 0);
            }
            6 => {
                asm.fcvtzs_2s(0, 0);
                asm.sqxtn_4h(0, 0);
                asm.sqxtn_8b(0, 0);
            }
            _ => {
                asm.fcvtzs_2s(0, 0);
                asm.sqxtn_4h(0, 0);
                asm.rev16_8b(0, 0);
            }
        }
        asm.fmov_w_s(VALUE, 0);
        let _ = one;
    }

    fn compare(&mut self, op: &Op, second: bool) {
        let (mut a, mut b) = (
            self.float(op.a(), true, false),
            self.float(op.b(), true, false),
        );
        if second {
            self.asm.dup_second(0, a);
            self.asm.dup_second(1, b);
            (a, b) = (0, 1);
        }
        self.asm.fcmp(a, b);
        self.set_field(op.d() >> 2, Compared::Float);
    }

    /// Opcodes 59 (`single`) and 63.
    fn scalar(&mut self, op: &Op, single: bool) {
        if op.rc() {
            return self.interpret(op.0);
        }
        let short = op.0 >> 1 & 31;
        let long = op.0 >> 1 & 0x3FF;
        let arithmetic = matches!(short, 18 | 20 | 21 | 24 | 25 | 28..=31);
        if single || arithmetic || matches!(short, 23 | 26) {
            let known = arithmetic || !single;
            if !known || short == 24 && !single {
                return self.interpret(op.0);
            }
            let needs = |numbers: &[u32]| numbers.contains(&short);
            let a = if needs(&[24, 26]) {
                0
            } else {
                self.float(op.a(), true, false)
            };
            let b = if short == 25 {
                0
            } else {
                self.float(op.b(), true, false)
            };
            let c = if short >= 25 && short != 26 || short == 23 {
                self.float(op.c(), true, false)
            } else {
                0
            };
            let d = self.float(op.d(), !single, true);
            let asm = &mut self.asm;
            match short {
                18 => asm.fdiv(0, a, b),
                20 => asm.fsub(0, a, b),
                21 => asm.fadd(0, a, b),
                23 => {
                    asm.fcmp_zero(a);
                    asm.fcsel(0, c, b, Cond::Ge);
                    self.flags = None;
                }
                24 => {
                    asm.fmov_one(1);
                    asm.fdiv(0, 1, b);
                }
                25 => asm.fmul(0, a, c),
                26 => {
                    asm.fsqrt(0, b);
                    asm.fmov_one(1);
                    asm.fdiv(0, 1, 0);
                }
                28 | 30 => asm.fnmsub(0, a, c, b),
                _ => asm.fmadd(0, a, c, b),
            }
            let asm = &mut self.asm;
            if short >= 30 {
                asm.fneg(0, 0);
            }
            if single {
                asm.fcvt_s_d(0, 0);
                asm.fcvt_d_s(0, 0);
                asm.dup_first(d, 0);
            } else {
                asm.ins_first_first(d, 0);
            }
            return;
        }
        match long {
            0 | 32 => self.compare(op, false),
            12 => {
                let b = self.float(op.b(), true, false);
                let d = self.float(op.d(), false, true);
                self.asm.fcvt_s_d(0, b);
                self.asm.fcvt_d_s(0, 0);
                self.asm.dup_first(d, 0);
            }
            15 => {
                let b = self.float(op.b(), true, false);
                let d = self.float(op.d(), true, true);
                self.asm.fcvtzs(VALUE, b);
                self.asm.set(0, 0x8000_0000);
                self.asm.fcmp(b, b);
                self.asm.csel(VALUE, 0, VALUE, Cond::Vs);
                self.asm.set_x(0, 0xFFF8_0000_0000_0000);
                self.asm.orr_x(VALUE, VALUE, 0);
                self.asm.fmov_d_x(0, VALUE);
                self.asm.ins_first_first(d, 0);
                self.flags = None;
            }
            40 | 72 | 136 | 264 => {
                let b = self.float(op.b(), true, false);
                let d = self.float(op.d(), true, true);
                match long {
                    40 => self.asm.fneg(0, b),
                    72 => return self.asm.ins_first_first(d, b),
                    _ => self.asm.fabs(0, b),
                }
                if long == 136 {
                    self.asm.fneg(0, 0);
                }
                self.asm.ins_first_first(d, 0);
            }
            _ => self.interpret(op.0),
        }
    }

    fn paired(&mut self, op: &Op) {
        let (short, long) = (op.0 >> 1 & 31, op.0 >> 1 & 0x3FF);
        if short == 6 || short == 7 {
            self.indexed(op);
            let format = (op.0 >> 7 & 7) as usize;
            return self.quantized(op, short == 7, op.0 & 0x400 != 0, format, op.0 & 0x40 != 0);
        }
        if op.rc() || long == 1014 {
            return self.interpret(op.0);
        }
        match long {
            0 | 32 => return self.compare(op, false),
            64 | 96 => return self.compare(op, true),
            _ => {}
        }
        let moves = matches!(long, 40 | 72 | 136 | 264);
        let merges = matches!(long, 528 | 560 | 592 | 624);
        if moves || merges {
            let a = if merges {
                self.float(op.a(), true, false)
            } else {
                0
            };
            let b = self.float(op.b(), true, false);
            let d = self.float(op.d(), false, true);
            let asm = &mut self.asm;
            match long {
                40 => asm.fneg2(d, b),
                72 => asm.mov_q(d, b),
                136 => {
                    asm.fabs2(d, b);
                    asm.fneg2(d, d);
                }
                264 => asm.fabs2(d, b),
                528 => asm.zip1(d, a, b),
                // First of a, second of b.
                560 => {
                    asm.mov_q(0, b);
                    asm.ins_first_first(0, a);
                    asm.mov_q(d, 0);
                }
                // Second of a, first of b: the middle of both.
                592 => asm.put(0x6E00_4000 | b << 16 | a << 5 | d),
                _ => asm.zip2(d, a, b),
            }
            return;
        }
        if !matches!(short, 10..=15 | 18 | 20 | 21 | 23..=26 | 28..=31) {
            return self.interpret(op.0);
        }
        let a = if matches!(short, 24 | 26) {
            0
        } else {
            self.float(op.a(), true, false)
        };
        let b = if matches!(short, 12 | 13 | 25) {
            0
        } else {
            self.float(op.b(), true, false)
        };
        let c = if matches!(short, 18 | 20 | 21 | 24 | 26) {
            0
        } else {
            self.float(op.c(), true, false)
        };
        let d = self.float(op.d(), false, true);
        let asm = &mut self.asm;
        match short {
            10 | 11 => {
                // The first of a plus the second of b, beside a number of c.
                asm.dup_second(0, b);
                asm.fadd(0, a, 0);
                asm.fcvt_s_d(0, 0);
                asm.fcvt_d_s(0, 0);
                asm.mov_q(1, c);
                if short == 10 {
                    asm.ins_first_first(1, 0);
                } else {
                    asm.ins_second_first(1, 0);
                }
                return asm.mov_q(d, 1);
            }
            12 => asm.fmul2_first(0, a, c),
            13 => asm.fmul2_second(0, a, c),
            14 | 15 => {
                asm.mov_q(0, b);
                if short == 14 {
                    asm.fmla2_first(0, a, c);
                } else {
                    asm.fmla2_second(0, a, c);
                }
            }
            18 => asm.fdiv2(0, a, b),
            20 => asm.fsub2(0, a, b),
            21 => asm.fadd2(0, a, b),
            23 => {
                asm.fcmge2_zero(0, a);
                asm.bsl(0, c, b);
                return asm.mov_q(d, 0);
            }
            24 | 26 => {
                asm.fmov_one(1);
                asm.dup_first(1, 1);
                if short == 26 {
                    asm.fsqrt2(0, b);
                    asm.fdiv2(0, 1, 0);
                } else {
                    asm.fdiv2(0, 1, b);
                }
            }
            25 => asm.fmul2(0, a, c),
            28 | 30 => {
                asm.fneg2(0, b);
                asm.fmla2(0, a, c);
            }
            _ => {
                asm.mov_q(0, b);
                asm.fmla2(0, a, c);
            }
        }
        if short >= 30 {
            asm.fneg2(0, 0);
        }
        asm.fcvtn(0, 0);
        asm.fcvtl(d, 0);
    }
}
