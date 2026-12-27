//! Integer instructions.
//!
//! Registers hold 32 bits with zeros above them; results of 64 bits are cut by a move.

use std::mem::offset_of;

use super::arithmetic::{Alu, Shift};
use super::asm::{Cond, Place};
use super::asm::{RAX, RCX, RDX};
use super::conditions::{condition, Compared};
use super::stubs::{field, VALUE};
use super::translate::{Goal, Translator};
use crate::cpu::Cpu;
use crate::interp::Op;
use crate::jit::regs::Reg;

const CARRY: usize = offset_of!(Cpu, ca);

impl Translator<'_> {
    pub(super) fn instruction(&mut self, code: u32, ends: bool) {
        let op = &Op(code);
        match code >> 26 {
            4 | 48..=57 | 59..=61 | 63 => self.floating(code),
            7 => {
                let a = self.read(op.a());
                let d = self.write(op.d());
                self.asm.mul_const(d, a, op.simm());
            }
            8 => {
                let a = self.read(op.a());
                let d = self.write(op.d());
                self.asm.set(VALUE, op.simm());
                self.asm.alu(Alu::Sub, VALUE, a);
                self.keep_carry(Cond::NotBelow);
                self.asm.mov(d, VALUE);
            }
            10 | 11 => {
                let (value, how) = if code >> 26 == 11 {
                    (op.simm(), Compared::Signed)
                } else {
                    (op.uimm(), Compared::Unsigned)
                };
                let a = self.read(op.a());
                self.asm.alu_const(Alu::Cmp, a, value);
                self.set_field(op.d() >> 2, how);
            }
            12 | 13 => {
                let a = self.read(op.a());
                let d = self.write(op.d());
                self.asm.mov(d, a);
                self.asm.alu_const(Alu::Add, d, op.simm());
                self.keep_carry(Cond::Below);
                if code >> 26 == 13 {
                    self.record(&Op(1), d);
                }
            }
            14 | 15 => {
                let value = if code >> 26 == 14 {
                    op.simm()
                } else {
                    op.uimm() << 16
                };
                if op.a() == 0 {
                    let d = self.write(op.d());
                    self.asm.set(d, value);
                } else {
                    let a = self.read(op.a());
                    let d = self.write(op.d());
                    self.asm.lea(d, Place::At(a, value as i32));
                }
            }
            16 => {
                let to = (code & 0xFFFC) as i16 as i32 as u32;
                let base = if code & 2 != 0 { 0 } else { self.pc };
                let goal = base.wrapping_add(to);
                if goal == self.pc.wrapping_add(4) && !ends {
                    return self.interpret(code);
                }
                self.conditional(op, Goal::Known(goal), ends);
            }
            18 => self.unconditional(code),
            19 => match code >> 1 & 0x3FF {
                150 => {}
                0 => {
                    self.asm.zero_byte(VALUE, condition(op.a() >> 2));
                    self.asm.store(0, condition(op.d() >> 2), VALUE);
                }
                16 => self.conditional(op, Goal::Field(offset_of!(Cpu, lr)), ends),
                528 => self.conditional(op, Goal::Field(offset_of!(Cpu, ctr)), ends),
                kind @ (33 | 129 | 193 | 225 | 257 | 289 | 417 | 449) => {
                    self.condition_logic(op, kind);
                }
                _ => self.interpret_branch(code, ends),
            },
            20 => self.rotate_insert(op),
            21 => {
                let s = self.read(op.d());
                let a = self.write(op.a());
                self.rotate_mask(a, s, op);
                self.record(op, a);
            }
            23 => {
                let (s, b) = (self.read(op.d()), self.read(op.b()));
                let a = self.write(op.a());
                self.asm.mov(RCX, b);
                self.asm.mov(RAX, s);
                self.asm.rotate_left_by_rcx(RAX);
                self.asm.alu_const(Alu::And, RAX, op.mask());
                self.asm.mov(a, RAX);
                self.record(op, a);
            }
            24..=29 => {
                let s = self.read(op.d());
                let a = self.write(op.a());
                let kind = code >> 26;
                let value = op.uimm() << if kind & 1 != 0 { 16 } else { 0 };
                let what = match kind {
                    24 | 25 => Alu::Or,
                    26 | 27 => Alu::Xor,
                    _ => Alu::And,
                };
                self.asm.mov(a, s);
                if value != 0 || what == Alu::And {
                    self.asm.alu_const(what, a, value);
                }
                if what == Alu::And {
                    self.record(&Op(1), a);
                }
            }
            31 => self.group31(op, ends),
            kind @ 32..=45 => {
                let update = kind & 1 != 0;
                self.access(op, kind & !1, update, false);
            }
            46 | 47 => self.multiple(op, code >> 26 == 46),
            _ => self.interpret_branch(code, ends),
        }
    }

    /// The carry from this machine's flags. For a subtraction those have the opposite.
    fn keep_carry(&mut self, when: Cond) {
        self.asm.store_if(when, field(CARRY));
    }

    fn rotate_mask(&mut self, d: Reg, s: Reg, op: &Op) {
        let (by, begin, end) = (op.b() as u32, op.0 >> 6 & 31, op.0 >> 1 & 31);
        let asm = &mut self.asm;
        if by != 0 && begin == 0 && end == 31 - by {
            asm.mov(d, s);
            return asm.shift_const(Shift::Left, d, by);
        }
        if by != 0 && end == 31 && begin == 32 - by {
            asm.mov(d, s);
            return asm.shift_const(Shift::Right, d, begin);
        }
        let mut from = s;
        if by != 0 {
            asm.rotate_right(false, d, s, 32 - by);
            from = d;
        }
        match op.mask() {
            0xFF => asm.zero_byte(d, from),
            0xFFFF => asm.zero_half(d, from),
            mask => {
                asm.mov(d, from);
                if mask != u32::MAX {
                    asm.alu_const(Alu::And, d, mask);
                }
            }
        }
    }

    fn rotate_insert(&mut self, op: &Op) {
        let s = self.read(op.d());
        let a = self.change(op.a());
        let (by, mask) = (op.b() as u32, op.mask());
        self.asm.rotate_right(false, VALUE, s, (32 - by) % 32);
        self.asm.alu_const(Alu::And, VALUE, mask);
        self.asm.alu_const(Alu::And, a, !mask);
        self.asm.alu(Alu::Or, a, VALUE);
        self.record(op, a);
    }

    fn group31(&mut self, op: &Op, ends: bool) {
        let kind = op.0 >> 1 & 0x3FF;
        if op.oe() && is_arithmetic(kind & 0x1FF) {
            return self.interpret(op.0);
        }
        match kind {
            0 | 32 => {
                let (a, b) = (self.read(op.a()), self.read(op.b()));
                self.asm.alu(Alu::Cmp, a, b);
                let how = if kind == 0 {
                    Compared::Signed
                } else {
                    Compared::Unsigned
                };
                self.set_field(op.d() >> 2, how);
            }
            _ if is_arithmetic(kind) => self.arithmetic(op, kind),
            28 | 60 | 124 | 284 | 316 | 412 | 444 | 476 => self.logic(op, kind),
            24 | 536 | 792 => self.shift(op, kind),
            26 | 922 | 954 => {
                let s = self.read(op.d());
                let a = self.write(op.a());
                match kind {
                    26 => self.asm.leading_zeros(a, s),
                    922 => self.asm.sign_half(a, s),
                    _ => self.asm.sign_byte(a, s),
                }
                self.record(op, a);
            }
            824 => {
                let by = op.b() as u32;
                let s = self.read(op.d());
                let a = self.write(op.a());
                // The carry tells that the number is negative and lost bits: then more
                // than the sign is left of these bits.
                const SIGN: u32 = 1 << 31;
                self.asm.mov(VALUE, s);
                self.asm.alu_const(Alu::And, VALUE, SIGN | ((1 << by) - 1));
                self.asm.alu_const(Alu::Cmp, VALUE, SIGN);
                self.keep_carry(Cond::Above);
                self.asm.mov(a, s);
                if by != 0 {
                    self.asm.shift_const(Shift::RightSigned, a, by);
                }
                self.record(op, a);
            }
            19 => {
                let d = self.write(op.d());
                self.asm.zero_byte(RAX, condition(0));
                for i in 1..8 {
                    self.asm.shift_const(Shift::Left, RAX, 4);
                    self.asm.zero_byte(RDX, condition(i));
                    self.asm.alu(Alu::Or, RAX, RDX);
                }
                self.asm.mov(d, RAX);
            }
            144 => {
                let s = self.read(op.d());
                for i in (0..8).filter(|i| op.0 >> 12 >> (7 - i) & 1 != 0) {
                    self.asm.rotate_right(false, VALUE, s, 28 - 4 * i);
                    self.asm.alu_const(Alu::And, VALUE, 15);
                    self.asm.store(0, condition(i as usize), VALUE);
                }
            }
            339 | 467 if matches!(op.spr(), 8 | 9) => {
                let place = field(if op.spr() == 8 {
                    offset_of!(Cpu, lr)
                } else {
                    offset_of!(Cpu, ctr)
                });
                if kind == 339 {
                    let d = self.write(op.d());
                    self.asm.mov(d, place);
                } else {
                    let s = self.read(op.d());
                    self.asm.store(2, place, s);
                }
            }
            1014 => self.clear_line(op),
            // Caches, address translation and the order of accesses.
            54 | 86 | 246 | 278 | 370 | 470 | 566 | 598 | 854 => {}
            // Loads and stores in the order of the opcodes with displacement.
            _ if kind & 31 == 23 && kind >> 5 < 14 => {
                self.access(op, (32 + (kind >> 5)) & !1, kind & 32 != 0, true);
            }
            535 | 567 | 599 | 631 | 663 | 695 | 727 | 759 | 983 => self.floating(op.0),
            // Blocks may be out of date now: they are only looked at outside of them.
            982 => {
                self.interpret(op.0);
                self.leave();
            }
            _ if ends => self.interpret_branch(op.0, true),
            _ => self.interpret(op.0),
        }
    }

    fn logic(&mut self, op: &Op, kind: u32) {
        let (s, b) = (self.read(op.d()), self.read(op.b()));
        let a = self.write(op.a());
        let asm = &mut self.asm;
        match kind {
            60 => asm.and_not(a, b, s),
            412 => {
                asm.mov(VALUE, b);
                asm.not(VALUE);
                asm.alu(Alu::Or, VALUE, s);
                asm.mov(a, VALUE);
            }
            _ => {
                let what = match kind {
                    28 | 476 => Alu::And,
                    124 | 444 => Alu::Or,
                    _ => Alu::Xor,
                };
                // Either may be the goal as well; most have the same number twice.
                let (first, second) = if a == b { (b, s) } else { (s, b) };
                asm.mov(a, first);
                if s != b || what == Alu::Xor {
                    asm.alu(what, a, second);
                }
                if matches!(kind, 124 | 284 | 476) {
                    asm.not(a);
                }
            }
        }
        self.record(op, a);
    }

    /// Shifts by a register: from 32 on nothing is left, or only the sign.
    fn shift(&mut self, op: &Op, kind: u32) {
        let (s, b) = (self.read(op.d()), self.read(op.b()));
        let a = self.write(op.a());
        let asm = &mut self.asm;
        match kind {
            24 => {
                asm.shift_by(Shift::Left, true, VALUE, s, b);
                asm.mov(a, VALUE);
            }
            536 => asm.shift_by(Shift::Right, true, a, s, b),
            _ => {
                // It lost bits if the way back leads elsewhere.
                asm.sign_word(RAX, s);
                asm.shift_by(Shift::RightSigned, true, RDX, RAX, b);
                asm.shift_by(Shift::Left, true, RCX, RDX, b);
                asm.alu_x(Alu::Xor, RCX, RAX);
                asm.set(RCX, 0);
                asm.mov(a, RDX);
                let none = asm.jump_if(Cond::Equal);
                asm.shift_const(Shift::Right, RAX, 31);
                asm.mov(RCX, RAX);
                asm.fill_here(none);
                asm.store(0, field(CARRY), RCX);
            }
        }
        self.record(op, a);
    }

    fn arithmetic(&mut self, op: &Op, kind: u32) {
        let a = self.read(op.a());
        let one = matches!(kind, 104 | 200 | 202 | 232 | 234);
        let b = if one { a } else { self.read(op.b()) };
        let d = self.write(op.d());
        let asm = &mut self.asm;
        match kind {
            266 => asm.lea(d, Place::Sum(a, b, 0)),
            40 if d != a => {
                asm.mov(d, b);
                asm.alu(Alu::Sub, d, a);
            }
            8 | 40 => {
                asm.mov(VALUE, b);
                asm.alu(Alu::Sub, VALUE, a);
                if kind == 8 {
                    self.keep_carry(Cond::NotBelow);
                }
                self.asm.mov(d, VALUE);
            }
            10 => {
                asm.mov(VALUE, a);
                asm.alu(Alu::Add, VALUE, b);
                self.keep_carry(Cond::Below);
                self.asm.mov(d, VALUE);
            }
            104 => {
                asm.mov(d, a);
                asm.neg(d);
            }
            136 | 200 => {
                // This machine subtracts one more if the carry was not set.
                if kind == 136 {
                    asm.mov(VALUE, b);
                } else {
                    asm.set(VALUE, 0);
                }
                asm.alu_byte_const(Alu::Cmp, field(CARRY), 1);
                asm.alu(Alu::Sbb, VALUE, a);
                self.keep_carry(Cond::NotBelow);
                self.asm.mov(d, VALUE);
            }
            138 | 202 | 232 | 234 => {
                asm.mov(VALUE, a);
                if kind == 232 {
                    asm.not(VALUE);
                }
                asm.zero_byte(RDX, field(CARRY));
                // Brings the carry into the flags.
                asm.alu_const(Alu::Add, RDX, u32::MAX);
                match kind {
                    138 => asm.alu(Alu::Adc, VALUE, b),
                    202 => asm.alu_const(Alu::Adc, VALUE, 0),
                    _ => asm.alu_const(Alu::Adc, VALUE, u32::MAX),
                }
                self.keep_carry(Cond::Below);
                self.asm.mov(d, VALUE);
            }
            235 => {
                asm.mov(VALUE, a);
                asm.mul(VALUE, b);
                asm.mov(d, VALUE);
            }
            11 | 75 => {
                if kind == 11 {
                    asm.mov(RAX, a);
                    asm.mul_x(RAX, b);
                } else {
                    asm.sign_word(RAX, a);
                    asm.sign_word(RDX, b);
                    asm.mul_x(RAX, RDX);
                }
                asm.shift_x_const(Shift::Right, RAX, 32);
                asm.mov(d, RAX);
            }
            459 => {
                // Divided by 0 gives 0.
                asm.set(RAX, 0);
                asm.test(b, b);
                let zero = asm.jump_if(Cond::Equal);
                asm.mov(RAX, a);
                asm.set(RDX, 0);
                asm.div(b);
                asm.fill_here(zero);
                asm.mov(d, RAX);
            }
            _ => {
                // Nothing divided by 0, and the one quotient that does not fit: this
                // machine stops the program for both.
                asm.lea(RAX, Place::At(b, 1));
                asm.alu_const(Alu::Cmp, RAX, 1);
                let special = asm.jump_if(Cond::NotAbove);
                asm.mov(RAX, a);
                asm.sign_into_rdx();
                asm.div_signed(b);
                asm.mov(d, RAX);
                let gives = (vec![(op.a(), a), (op.b(), b)], Vec::new());
                let takes = (vec![(op.d(), d)], Vec::new());
                self.lend_if(vec![special], op.0 & !1, gives, takes);
            }
        }
        self.record(op, d);
    }
}

fn is_arithmetic(kind: u32) -> bool {
    matches!(
        kind,
        8 | 10 | 11 | 40 | 75 | 104 | 136 | 138 | 200 | 202 | 232 | 234 | 235 | 266 | 459 | 491
    )
}
