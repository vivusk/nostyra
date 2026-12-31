//! Instructions with floating-point registers. They do what `plain.rs` does with `fpu.rs`.
//!
//! The machine calculates as the program's mode says, and takes what is too small for zero.
//! Where its result could be another one than the interpreter's, that runs the instruction:
//! what is not a number has other bits here, and a few kinds round in a way of their own.

use std::mem::offset_of;

use super::access::{Address, Moved};
use super::block::{Cold, Order, Translator};
use super::names::{fr, r, Hole, Reg, AT, CPU, T, V0, VALUE};
use crate::cpu::{fpscr, Cpu};
use crate::op::{kind as k, Op};

/// The first register of a pair that is moved: odd numbers mean the other bank.
fn moved_pair(n: usize) -> usize {
    n & 14 | (n & 1) << 4
}

const FPUL: usize = offset_of!(Cpu, fpul);

fn number_at(n: usize) -> usize {
    offset_of!(Cpu, f) + n * 4
}

impl Translator<'_> {
    pub(super) fn with_numbers(&mut self, op: Op) {
        let (n, m) = (op.n(), op.m());
        let (fn_, fm) = (fr(n), fr(m));
        match op.kind() {
            k::Fldi0 => self.asm.set_s(fn_, 0),
            k::Fldi1 => self.asm.set_s(fn_, 0x3F80_0000),
            k::FmovReg if self.mode.has_pairs() => self.move_pair(moved_pair(n), moved_pair(m)),
            k::FmovReg => self.asm.fmov_s(fn_, fm),
            k::Flds => self.asm.str_s(fn_, CPU, FPUL),
            k::Fsts => self.asm.ldr_s(fn_, CPU, FPUL),
            k::Fabs => self.asm.fabs_s(fn_, fn_),
            k::Fneg => self.asm.fneg_s(fn_, fn_),
            k::FmovLoad..=k::FmovLoadInc => {
                let to = self.moved(n);
                let at = if op.kind() == k::FmovLoadIndex {
                    self.at_index(m)
                } else {
                    self.at(m, 0)
                };
                let by = match op.kind() {
                    k::FmovLoadInc => 1 << to.size(),
                    _ => 0,
                };
                self.load(op, at, to, |this| {
                    if by != 0 {
                        this.asm.add_const(r(m), r(m), by, 0);
                    }
                });
                self.moves(m, by);
            }
            k::FmovStore..=k::FmovStoreDec => self.store_number(op),
            k::Fschg => {
                self.turn_bit(fpscr::PAIRS);
                self.change_pairs();
            }
            k::Frchg => {
                self.asm.swap_banks(self.stubs);
                self.turn_bit(fpscr::BANK);
            }
            k::Ftrv => {
                let rare = self.asm.transform(self.stubs, n / 4);
                self.rarely(vec![rare], op);
            }
            k::Fipr => {
                let rare = self.asm.inner_product(n / 4, m / 4);
                self.asm.fmov_s(fr(n / 4 * 4 + 3), V0);
                self.rarely(vec![rare], op);
            }
            _ if self.mode.is_double() => self.execute(op),
            k::FcmpEq => self.asm.fcset_eq(T, fn_, fm),
            k::FcmpGt => self.asm.fcset_gt(T, fn_, fm),
            k::Fadd..=k::Fdiv | k::Fmac | k::Fsqrt | k::FloatFpul | k::Ftrc => self.calculate(op),
            _ => self.execute(op),
        }
    }

    fn turn_bit(&mut self, bit: u32) {
        self.asm.ldr(VALUE, CPU, offset_of!(Cpu, fpscr));
        self.asm.eor_x_const(VALUE, VALUE, bit.into(), 0);
        self.asm.str(VALUE, CPU, offset_of!(Cpu, fpscr));
    }

    /// What FMOV moves between memory and registers.
    fn moved(&self, n: usize) -> Moved {
        if self.mode.has_pairs() {
            Moved::Pair(moved_pair(n))
        } else {
            Moved::Single(n)
        }
    }

    fn store_number(&mut self, op: Op) {
        let n = op.n();
        let from = self.moved(op.m());
        let is_before = op.kind() == k::FmovStoreDec;
        let at: Address = match op.kind() {
            k::FmovStore => self.at(n, 0),
            k::FmovStoreIndex => self.at_index(n),
            _ => self.at_before(n, from.size()),
        };
        self.store(op, at, from, |this| {
            if is_before {
                this.asm.mov(r(n), AT);
            }
        });
        if is_before {
            self.moves(n, (1_u32 << from.size()).wrapping_neg());
        }
    }

    fn move_pair(&mut self, to: usize, from: usize) {
        if to == from {
            return;
        }
        for i in 0..2 {
            let (to, from) = (to + i, from + i);
            match (to < 16, from < 16) {
                (true, true) => self.asm.fmov_s(fr(to), fr(from)),
                (true, false) => self.asm.ldr_s(fr(to), CPU, number_at(from)),
                (false, true) => self.asm.str_s(fr(from), CPU, number_at(to)),
                (false, false) => {
                    self.asm.ldr(VALUE, CPU, number_at(from));
                    self.asm.str(VALUE, CPU, number_at(to));
                }
            }
        }
    }

    /// Calculations with 32 bits.
    fn calculate(&mut self, op: Op) {
        let kind = op.kind();
        let (n, m) = (fr(op.n()), fr(op.m()));
        if kind == k::Ftrc {
            // Numbers only: what is none has a result of its own.
            let rare = self.asm.if_rare(n);
            self.asm.fcvtzs_w(VALUE, n);
            self.asm.str(VALUE, CPU, FPUL);
            return self.rarely(vec![rare], op);
        }
        match kind {
            k::Fadd => self.asm.fadd_s(V0, n, m),
            k::Fsub => self.asm.fsub_s(V0, n, m),
            k::Fmul => self.asm.fmul_s(V0, n, m),
            k::Fdiv => self.asm.fdiv_s(V0, n, m),
            k::Fsqrt => self.asm.fsqrt_s(V0, n),
            k::Fmac => self.asm.fmadd_s(V0, fr(0), m, n),
            _ => {
                self.asm.ldr(VALUE, CPU, FPUL);
                return self.asm.scvtf_w(n, VALUE);
            }
        }
        let rare = self.asm.if_rare(V0);
        let lost = self.asm.may_lose(kind, self.mode.cuts());
        let lost = lost.then(|| self.asm.if_zero(V0));
        let resume = self.asm.here();
        self.asm.fmov_s(n, V0);
        self.rarely(vec![rare], op);
        if let Some(hole) = lost {
            let mut order = self.order(op);
            order.done = self.asm.here();
            self.later(Cold::Zero {
                hole,
                kind,
                numbers: [n, m],
                resume,
                order,
            });
        }
    }

    /// The result `V0` is zero. That is right if the numbers were zero, too; else it may have
    /// been too small only before it was rounded.
    pub(super) fn zero(
        &mut self,
        hole: Hole,
        kind: u8,
        [n, m]: [Reg; 2],
        resume: usize,
        order: Order,
    ) {
        let asm = &mut self.asm;
        asm.fill_here(hole);
        asm.fcset_eq(VALUE, n, V0);
        if kind != k::Fdiv {
            asm.fcset_eq(AT, m, V0);
            if kind == k::Fmac {
                asm.fcset_eq(1, fr(0), V0);
                asm.orr(AT, AT, 1);
                asm.and(VALUE, VALUE, AT);
            } else {
                asm.orr(VALUE, VALUE, AT);
            }
        }
        let other = asm.cbz(VALUE);
        asm.jump_back(resume);
        asm.fill_here(other);
        self.run_order(order);
    }
}
