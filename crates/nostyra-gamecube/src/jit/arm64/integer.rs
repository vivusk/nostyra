//! Integer instructions, loads and stores.

use std::mem::offset_of;

use super::asm::{Cond, ZR};
use super::stubs::{load_raw, store_raw, AT, CPU, RAM, VALUE};
use super::translate::{Compared, Goal, Holds, Translator};
use crate::blocks::NEAR;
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
                self.asm.set(VALUE, op.simm());
                self.asm.mul(d, a, VALUE);
            }
            8 => {
                let a = self.read(op.a());
                let d = self.write(op.d());
                self.asm.set(VALUE, op.simm());
                self.asm.subs(d, VALUE, a);
                self.keep_carry();
            }
            10 | 11 => {
                let signed = code >> 26 == 11;
                let a = self.read(op.a());
                let value = if signed { op.simm() } else { op.uimm() };
                self.asm.cmp_const(a, value, 0);
                self.set_field(
                    op.d() >> 2,
                    if signed {
                        Compared::Signed
                    } else {
                        Compared::Unsigned
                    },
                );
            }
            12 | 13 => {
                let a = self.read(op.a());
                let d = self.write(op.d());
                self.asm.set(VALUE, op.simm());
                self.asm.adds(d, a, VALUE);
                self.keep_carry();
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
                    self.asm.add_const(d, a, value, VALUE);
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
                    let at = offset_of!(Cpu, cr);
                    self.asm.ldrb(VALUE, CPU, at + (op.a() >> 2));
                    self.asm.strb(VALUE, CPU, at + (op.d() >> 2));
                    self.flags = None;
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
                self.rotate_mask(a, s, op.b() as u32, op);
                self.record(op, a);
            }
            23 => {
                let (s, b) = (self.read(op.d()), self.read(op.b()));
                let a = self.write(op.a());
                self.asm.sub(VALUE, ZR, b);
                self.asm.ror(VALUE, s, VALUE);
                self.asm.and_const(a, VALUE, op.mask(), 0);
                self.record(op, a);
            }
            24..=29 => {
                let s = self.read(op.d());
                let a = self.write(op.a());
                let kind = code >> 26;
                let value = op.uimm() << if kind & 1 != 0 { 16 } else { 0 };
                match kind {
                    24 | 25 => self.asm.orr_const(a, s, value, VALUE),
                    26 | 27 => self.asm.eor_const(a, s, value, VALUE),
                    _ => {
                        self.asm.and_const(a, s, value, VALUE);
                        self.record(&Op(1), a);
                    }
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

    fn keep_carry(&mut self) {
        self.asm.cset(VALUE, Cond::Cs);
        self.asm.strb(VALUE, CPU, CARRY);
        self.flags = None;
    }

    /// Puts the carry into this machine's.
    fn bring_carry(&mut self) {
        self.asm.ldrb(VALUE, CPU, CARRY);
        self.asm.cmp_const(VALUE, 1, ZR);
        self.flags = None;
    }

    fn rotate_mask(&mut self, d: Reg, s: Reg, by: u32, op: &Op) {
        let (begin, end) = (op.0 >> 6 & 31, op.0 >> 1 & 31);
        if begin == 0 && end == 31 - by && by != 0 {
            self.asm.lsl_const(d, s, by);
        } else if end == 31 && by != 0 && 32 - begin <= by {
            self.asm.ubfx(d, s, 32 - by, 32 - begin);
        } else {
            let mut from = s;
            if by != 0 {
                self.asm.ror_const(VALUE, s, 32 - by);
                from = VALUE;
            }
            self.asm.and_const(d, from, op.mask(), 0);
        }
    }

    fn rotate_insert(&mut self, op: &Op) {
        let s = self.read(op.d());
        let a = self.change(op.a());
        let (by, begin, end) = (op.b() as u32, op.0 >> 6 & 31, op.0 >> 1 & 31);
        if begin <= end {
            let down = (64 - by - 1 - end) % 32;
            let mut from = s;
            if down != 0 {
                self.asm.ror_const(VALUE, s, down);
                from = VALUE;
            }
            self.asm.bfi(a, from, 31 - end, end - begin + 1);
        } else {
            self.asm.ror_const(VALUE, s, (32 - by) % 32);
            let mask = op.mask();
            self.asm.and_const(VALUE, VALUE, mask, 0);
            self.asm.and_const(a, a, !mask, 0);
            self.asm.orr(a, a, VALUE);
        }
        self.record(op, a);
    }

    /// Loads and stores of integers; `kind` is the primary opcode without its update bit.
    fn access(&mut self, op: &Op, kind: u32, update: bool, indexed: bool) {
        let (write, size) = match kind {
            32 => (false, 2),
            34 => (false, 0),
            36 => (true, 2),
            38 => (true, 0),
            40 | 42 => (false, 1),
            _ => (true, 1),
        };
        if indexed {
            self.indexed(op);
        } else {
            self.displaced(op, op.simm());
        }
        let a = if update { self.change(op.a()) } else { 0 };
        if write {
            let s = self.read(op.d());
            let holds = if size == 0 {
                Holds::Integer(s)
            } else {
                if size == 1 {
                    self.asm.rev16(VALUE, s);
                } else {
                    self.asm.rev(VALUE, s);
                }
                Holds::Value
            };
            let hole = self.check();
            let from = if size == 0 { s } else { VALUE };
            store_raw(&mut self.asm, size, from, RAM, 0);
            self.slow(hole, true, size, holds);
        } else {
            let d = self.write(op.d());
            let hole = self.check();
            let to = if size == 0 { d } else { VALUE };
            load_raw(&mut self.asm, size, to, RAM, 0);
            self.slow(hole, false, size, Holds::Integer(to));
            match kind {
                32 => self.asm.rev(d, VALUE),
                40 => self.asm.rev16(d, VALUE),
                42 => {
                    self.asm.rev16(VALUE, VALUE);
                    self.asm.sxth(d, VALUE);
                }
                _ => {}
            }
        }
        if update {
            self.asm.mov(a, AT);
        }
    }

    /// `lmw` and `stmw`; for these all registers from the first on are in memory's order.
    fn multiple(&mut self, op: &Op, load: bool) {
        if 32 - op.d() > 12 {
            return self.interpret(op.0);
        }
        self.displaced(op, op.simm());
        let registers: Vec<Reg> = (op.d()..32)
            .map(|r| if load { self.write(r) } else { self.read(r) })
            .collect();
        let hole = self.check();
        self.asm.add_x(0, RAM, 0);
        for (i, &reg) in registers.iter().enumerate() {
            if load {
                self.asm.ldr(VALUE, 0, 4 * i);
                self.asm.rev(reg, VALUE);
            } else {
                self.asm.rev(VALUE, reg);
                self.asm.str(VALUE, 0, 4 * i);
            }
        }
        self.resume_if(vec![hole], op.0);
    }

    fn group31(&mut self, op: &Op, ends: bool) {
        let kind = op.0 >> 1 & 0x3FF;
        if op.oe() && kind & 0x1FF != 0 && is_arithmetic(kind & 0x1FF) {
            return self.interpret(op.0);
        }
        match kind {
            0 | 32 => {
                let (a, b) = (self.read(op.a()), self.read(op.b()));
                self.asm.cmp(a, b);
                let how = if kind == 0 {
                    Compared::Signed
                } else {
                    Compared::Unsigned
                };
                self.set_field(op.d() >> 2, how);
            }
            _ if is_arithmetic(kind) => self.arithmetic(op, kind),
            24 | 536 | 28 | 60 | 124 | 284 | 316 | 412 | 444 | 476 => {
                let (s, b) = (self.read(op.d()), self.read(op.b()));
                let a = self.write(op.a());
                let asm = &mut self.asm;
                match kind {
                    24 => asm.lsl_x(a, s, b),
                    536 => asm.lsr_x(a, s, b),
                    28 => asm.and(a, s, b),
                    60 => asm.bic(a, s, b),
                    124 => {
                        asm.orr(a, s, b);
                        asm.orn(a, ZR, a);
                    }
                    284 => asm.eon(a, s, b),
                    316 => asm.eor(a, s, b),
                    412 => asm.orn(a, s, b),
                    444 if op.d() == op.b() => asm.mov(a, s),
                    444 => asm.orr(a, s, b),
                    _ => {
                        asm.and(a, s, b);
                        asm.orn(a, ZR, a);
                    }
                }
                if kind == 24 {
                    // The upper half of the 64-bit shift falls away.
                    self.asm.put(0x2A00_03E0 | a << 16 | a);
                }
                self.record(op, a);
            }
            26 | 922 | 954 => {
                let s = self.read(op.d());
                let a = self.write(op.a());
                match kind {
                    26 => self.asm.clz(a, s),
                    922 => self.asm.sxth(a, s),
                    _ => self.asm.sxtb(a, s),
                }
                self.record(op, a);
            }
            824 => {
                let by = op.b() as u32;
                let s = self.read(op.d());
                let a = self.write(op.a());
                if by == 0 {
                    self.asm.strb(ZR, CPU, CARRY);
                    self.asm.mov(a, s);
                } else {
                    self.asm.test_run(s, (1 << by) - 1);
                    self.asm.cset(VALUE, Cond::Ne);
                    self.asm.and_shifted_right(VALUE, VALUE, s, 31);
                    self.asm.strb(VALUE, CPU, CARRY);
                    self.asm.asr_const(a, s, by);
                    self.flags = None;
                }
                self.record(op, a);
            }
            19 => {
                let d = self.write(op.d());
                self.asm.set(d, 0);
                for i in 0..8 {
                    self.asm.ldrb(VALUE, CPU, offset_of!(Cpu, cr) + i);
                    self.asm.orr_shifted_left(d, VALUE, d, 4);
                }
            }
            144 => {
                let s = self.read(op.d());
                for i in (0..8).filter(|i| op.0 >> 12 >> (7 - i) & 1 != 0) {
                    self.asm.ubfx(VALUE, s, 28 - 4 * i, 4);
                    self.asm.strb(VALUE, CPU, offset_of!(Cpu, cr) + i as usize);
                }
                self.flags = None;
            }
            339 | 467 if matches!(op.spr(), 8 | 9) => {
                let at = if op.spr() == 8 {
                    offset_of!(Cpu, lr)
                } else {
                    offset_of!(Cpu, ctr)
                };
                if kind == 339 {
                    let d = self.write(op.d());
                    self.asm.ldr(d, CPU, at);
                } else {
                    let s = self.read(op.d());
                    self.asm.str(s, CPU, at);
                }
            }
            1014 => {
                self.indexed(op);
                self.asm.and_const(AT, AT, !31, ZR);
                self.asm.and_const(0, AT, NEAR, ZR);
                self.asm.set(VALUE, self.pc & NEAR);
                self.asm.cmp(0, VALUE);
                let own = self.asm.b_if(Cond::Eq);
                let hole = self.check();
                self.asm.add_x(0, RAM, 0);
                self.asm.zero_q(0);
                self.asm.stp_q(0, 0, 0, 0);
                self.resume_if(vec![own, hole], op.0);
            }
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

    fn arithmetic(&mut self, op: &Op, kind: u32) {
        let a = self.read(op.a());
        let one = matches!(kind, 104 | 200 | 202 | 232 | 234);
        let b = if one { ZR } else { self.read(op.b()) };
        let d = self.write(op.d());
        match kind {
            8 => {
                self.asm.subs(d, b, a);
                self.keep_carry();
            }
            10 => {
                self.asm.adds(d, a, b);
                self.keep_carry();
            }
            40 => self.asm.sub(d, b, a),
            104 => self.asm.sub(d, ZR, a),
            266 => self.asm.add(d, a, b),
            136 | 138 | 200 | 202 | 232 | 234 => {
                self.bring_carry();
                match kind {
                    136 => self.asm.sbcs(d, b, a),
                    138 | 202 => self.asm.adcs(d, a, b),
                    200 => self.asm.sbcs(d, ZR, a),
                    232 => {
                        self.asm.orn(VALUE, ZR, a);
                        self.asm.sbcs(d, VALUE, ZR);
                    }
                    _ => self.asm.sbcs(d, a, ZR),
                }
                self.keep_carry();
            }
            235 => self.asm.mul(d, a, b),
            11 | 75 => {
                if kind == 11 {
                    self.asm.umull(d, a, b);
                } else {
                    self.asm.smull(d, a, b);
                }
                self.asm.lsr_x_const(d, d, 32);
            }
            459 => self.asm.udiv(d, a, b),
            _ => {
                // Nothing divided by 0, and the one quotient that does not fit.
                let zero = self.asm.cbz(b);
                self.asm.cmp_const(b, u32::MAX, ZR);
                let minus = self.asm.b_if(Cond::Eq);
                self.asm.sdiv(d, a, b);
                self.flags = None;
                self.resume_if(vec![zero, minus], op.0 & !1);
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
