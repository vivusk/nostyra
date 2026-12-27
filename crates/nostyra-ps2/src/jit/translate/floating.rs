//! The floating-point unit. See `ee::fpu` and `crate::float`.

use super::block::Translator;
use super::calculate::single_by_bits;
use super::integers::{FCR31, FPR, FPU_ACC};
use super::names::VALUE;
use super::names::{Cond, Reg, ZR};
use super::vectors::{V0, V1, V2, V3};
use crate::ee::cpu::fcr31;
use crate::ee::op::Op;
use crate::float;
use crate::jit::machine::ORDERS_ZEROS;

const NOW: u32 = fcr31::INVALID | fcr31::DIVIDED_BY_ZERO;
const INVALID: u32 = fcr31::INVALID | fcr31::STICKY_INVALID;
const DIVIDED: u32 = fcr31::DIVIDED_BY_ZERO | fcr31::STICKY_DIVIDED;
const SIGN: u32 = 0x8000_0000;

impl Translator<'_> {
    pub fn floating(&mut self, op: Op) -> bool {
        let (rt, fs, fd) = (op.rt() as u8, op.rd() as u8, op.sa() as u8);
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        match op.rs() {
            0 => {
                if rt != 0 {
                    let s = regs.vectors.read(asm, FPR + fs);
                    let d = regs.write32(asm, rt);
                    asm.fmov_w_s(d, s);
                }
            }
            4 => {
                let t = regs.read32(asm, rt);
                let d = regs.vectors.write(asm, FPR + fs, 0);
                asm.fmov_s_w(d, t);
            }
            2 if fs == 31 && rt != 0 => {
                let s = regs.read32(asm, FCR31);
                let d = regs.write32(asm, rt);
                asm.mov(d, s);
            }
            16 => return self.single(op),
            20 if op.function() == 32 => {
                let s = regs.vectors.read(asm, FPR + fs);
                let d = regs.vectors.write(asm, FPR + fd, 15);
                asm.scvtf_s(d, s);
            }
            _ => return false,
        }
        true
    }

    /// A register's value as an operand of a calculation.
    fn number(&mut self, key: u8, spare: Reg) -> Reg {
        self.regs.vectors.operand(&mut self.asm, key, 1, spare)
    }

    fn single(&mut self, op: Op) -> bool {
        let (t, s, d) = (
            FPR + op.rt() as u8,
            FPR + op.rd() as u8,
            FPR + op.sa() as u8,
        );
        match op.function() {
            0..=2 | 24..=26 => {
                let (a, b) = (self.number(s, V0), self.number(t, V1));
                let to = if op.function() >= 24 { FPU_ACC } else { d };
                let to = self.regs.vectors.write(&mut self.asm, to, 15);
                match op.function() & 3 {
                    0 => self.asm.fadd_s(to, a, b),
                    1 => self.asm.fsub_s(to, a, b),
                    _ => self.asm.fmul_s(to, a, b),
                }
            }
            28..=31 => {
                let (a, b) = (self.number(s, V0), self.number(t, V1));
                let acc = self.number(FPU_ACC, V2);
                let to = if op.function() >= 30 { FPU_ACC } else { d };
                let to = self.regs.vectors.write(&mut self.asm, to, 15);
                self.asm.fmul_s(V3, a, b);
                if op.function() & 1 == 0 {
                    self.asm.fadd_s(to, acc, V3);
                } else {
                    self.asm.fsub_s(to, acc, V3);
                }
            }
            3 => self.divide(s, t, d),
            4 | 22 => self.root(s, t, d, op.function() == 22),
            5..=7 => {
                let (asm, regs) = (&mut self.asm, &mut self.regs.vectors);
                let clean = regs.clean(s);
                let a = regs.read(asm, s);
                let to = regs.write(asm, d, clean);
                match op.function() {
                    5 => asm.fabs_s(to, a),
                    6 => asm.mov_q(to, a),
                    _ => asm.fneg_s(to, a),
                }
            }
            36 => {
                let a = self.number(s, V0);
                let to = self.regs.vectors.write(&mut self.asm, d, 0);
                self.asm.fcvtzs_s(to, a);
            }
            40 | 41 => self.choose(s, t, d, op.function() == 40),
            48 => {
                let fcr = self.regs.write_changed(&mut self.asm, FCR31);
                self.asm.and_const(fcr, fcr, !fcr31::CONDITION, VALUE);
            }
            50 | 52 | 54 => {
                let (a, b) = (self.number(s, V0), self.number(t, V1));
                self.asm.fcmp(a, b);
                self.asm.cset(
                    0,
                    match op.function() {
                        50 => Cond::Eq,
                        52 => Cond::Mi,
                        _ => Cond::Ls,
                    },
                );
                let fcr = self.regs.write_changed(&mut self.asm, FCR31);
                self.asm.bfi(fcr, 0, fcr31::CONDITION.trailing_zeros(), 1);
            }
            _ => return false,
        }
        true
    }

    fn choose(&mut self, s: u8, t: u8, d: u8, larger: bool) {
        let (asm, regs) = (&mut self.asm, &mut self.regs.vectors);
        let clean = ORDERS_ZEROS && regs.clean(s) & regs.clean(t) & 1 != 0;
        let (a, b) = (regs.read(asm, s), regs.read(asm, t));
        if clean {
            let to = regs.write(asm, d, 15);
            if larger {
                asm.fmax_s(to, a, b);
            } else {
                asm.fmin_s(to, a, b);
            }
        } else {
            let from = single_by_bits(asm, larger, a, b);
            let to = regs.write(asm, d, 0);
            asm.mov_q(to, from);
        }
    }

    /// The sign of `from` with the largest number, into V0.
    fn largest(&mut self, sign: Reg) {
        self.asm.and_const(0, sign, SIGN, ZR);
        self.asm.set(1, float::LARGEST);
        self.asm.orr(0, 0, 1);
        self.asm.fmov_s_w(V0, 0);
    }

    fn divide(&mut self, s: u8, t: u8, d: u8) {
        let raw = [s, t].map(|key| self.regs.vectors.read(&mut self.asm, key));
        let (a, b) = (self.number(s, V0), self.number(t, V1));
        let fcr = self.regs.write_changed(&mut self.asm, FCR31);
        let to = self.regs.vectors.write(&mut self.asm, d, 15);
        let asm = &mut self.asm;
        asm.and_const(fcr, fcr, !NOW, VALUE);
        asm.fcmp_zero(b);
        let zero = asm.b_if(Cond::Eq);
        asm.fdiv_s(V2, a, b);
        let done = asm.b();
        asm.fill_here(zero);
        asm.fcmp_zero(a);
        asm.set(0, INVALID);
        asm.set(1, DIVIDED);
        asm.csel(0, 0, 1, Cond::Eq);
        asm.orr(fcr, fcr, 0);
        asm.fmov_w_s(0, raw[0]);
        asm.fmov_w_s(1, raw[1]);
        asm.eor(0, 0, 1);
        self.largest(0);
        self.asm.mov_q(V2, V0);
        self.asm.fill_here(done);
        self.asm.mov_q(to, V2);
    }

    /// `sqrt` of `t`, or `s` divided by it.
    fn root(&mut self, s: u8, t: u8, d: u8, divides: bool) {
        let raw = [s, t].map(|key| self.regs.vectors.read(&mut self.asm, key));
        let b = self.number(t, V1);
        let a = if divides { self.number(s, V0) } else { V0 };
        let fcr = self.regs.write_changed(&mut self.asm, FCR31);
        let to = self.regs.vectors.write(&mut self.asm, d, 15);
        let asm = &mut self.asm;
        asm.and_const(fcr, fcr, !NOW, VALUE);
        asm.fabs_s(V2, b);
        asm.fsqrt_s(V2, V2);
        if divides {
            asm.fdiv_s(V2, a, V2);
        }
        asm.fcmp_zero(b);
        let usual = asm.b_if(Cond::Gt);
        let zero = asm.b_if(Cond::Eq);
        asm.set(0, INVALID);
        asm.orr(fcr, fcr, 0);
        let done = asm.b();
        asm.fill_here(zero);
        asm.fmov_w_s(0, raw[1]);
        if divides {
            asm.set(1, DIVIDED);
            asm.orr(fcr, fcr, 1);
            asm.fmov_w_s(1, raw[0]);
            asm.eor(0, 0, 1);
            self.largest(0);
        } else {
            asm.and_const(0, 0, SIGN, ZR);
            asm.fmov_s_w(V0, 0);
        }
        self.asm.mov_q(V2, V0);
        self.asm.fill_here(usual);
        self.asm.fill_here(done);
        self.asm.mov_q(to, V2);
    }
}
