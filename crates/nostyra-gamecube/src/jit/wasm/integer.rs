//! Integer instructions.

use super::asm::{op, Hint, Kind};
use super::conditions::How;
use super::translate::{Goal, Translator, CA, CTR, LR};
use crate::interp::Op;

const SIGN: u32 = 1 << 31;

impl Translator<'_> {
    pub(super) fn instruction(&mut self, code: u32, ends: bool) {
        let op = &Op(code);
        match code >> 26 {
            4 | 48..=57 | 59..=61 | 63 => self.floating(code),
            7 => {
                self.read(op.a());
                self.asm.with(op.simm(), op::I32_MUL);
                self.write(op.d());
            }
            8 => {
                let a = self.hold(op.a());
                self.asm.i32(op.simm());
                self.asm.get(a);
                self.asm.op(op::I32_GE_U);
                self.write(CA);
                self.asm.i32(op.simm());
                self.asm.get(a);
                self.asm.op(op::I32_SUB);
                self.write(op.d());
            }
            10 | 11 => {
                let (value, how) = if code >> 26 == 11 {
                    (op.simm(), How::Signed)
                } else {
                    (op.uimm(), How::Unsigned)
                };
                self.read(op.a());
                self.compare(op.d() >> 2, how, None, value);
            }
            12 | 13 => {
                self.read(op.a());
                self.asm.with(op.simm(), op::I32_ADD);
                self.write(op.d());
                self.read(op.d());
                self.asm.with(op.simm(), op::I32_LT_U);
                self.write(CA);
                if code >> 26 == 13 {
                    self.record(&Op(1), op.d());
                }
            }
            14 | 15 => {
                let value = if code >> 26 == 14 {
                    op.simm()
                } else {
                    op.uimm() << 16
                };
                if op.a() == 0 {
                    self.asm.i32(value);
                } else {
                    self.read(op.a());
                    self.asm.with(value, op::I32_ADD);
                }
                self.write(op.d());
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
                0 => self.move_condition(op),
                16 => self.conditional(op, Goal::Word(LR), ends),
                528 => self.conditional(op, Goal::Word(CTR), ends),
                kind @ (33 | 129 | 193 | 225 | 257 | 289 | 417 | 449) => {
                    self.condition_logic(op, kind);
                }
                _ => self.interpret_branch(code, ends),
            },
            20 => {
                let mask = op.mask();
                self.read(op.d());
                self.asm.with(op.b() as u32, op::I32_ROTL);
                self.asm.with(mask, op::I32_AND);
                self.read(op.a());
                self.asm.with(!mask, op::I32_AND);
                self.asm.op(op::I32_OR);
                self.write(op.a());
                self.record(op, op.a());
            }
            21 => {
                self.read(op.d());
                self.rotate_mask(op);
                self.write(op.a());
                self.record(op, op.a());
            }
            23 => {
                self.read(op.d());
                self.read(op.b());
                self.asm.op(op::I32_ROTL);
                self.asm.with(op.mask(), op::I32_AND);
                self.write(op.a());
                self.record(op, op.a());
            }
            24..=29 => {
                let kind = code >> 26;
                let value = op.uimm() << if kind & 1 != 0 { 16 } else { 0 };
                let what = match kind {
                    24 | 25 => op::I32_OR,
                    26 | 27 => op::I32_XOR,
                    _ => op::I32_AND,
                };
                self.read(op.d());
                if value != 0 || kind >= 28 {
                    self.asm.with(value, what);
                }
                self.write(op.a());
                if kind >= 28 {
                    self.record(&Op(1), op.a());
                }
            }
            31 => self.group31(op, ends),
            kind @ 32..=45 => self.access(op, kind & !1, kind & 1 != 0, false),
            46 | 47 => self.multiple(op, code >> 26 == 46),
            _ => self.interpret_branch(code, ends),
        }
    }

    fn rotate_mask(&mut self, op: &Op) {
        let (by, begin, end) = (op.b() as u32, op.0 >> 6 & 31, op.0 >> 1 & 31);
        if by != 0 && begin == 0 && end == 31 - by {
            return self.asm.with(by, op::I32_SHL);
        }
        if by != 0 && end == 31 && begin == 32 - by {
            return self.asm.with(begin, op::I32_SHR_U);
        }
        if by != 0 {
            self.asm.with(by, op::I32_ROTL);
        }
        if op.mask() != u32::MAX {
            self.asm.with(op.mask(), op::I32_AND);
        }
    }

    fn group31(&mut self, op: &Op, ends: bool) {
        let kind = op.0 >> 1 & 0x3FF;
        if op.oe() && is_arithmetic(kind & 0x1FF) {
            return self.interpret(op.0);
        }
        match kind {
            0 | 32 => {
                let how = if kind == 0 {
                    How::Signed
                } else {
                    How::Unsigned
                };
                self.read(op.a());
                self.compare(op.d() >> 2, how, Some(op.b()), 0);
            }
            _ if is_arithmetic(kind) => self.arithmetic(op, kind),
            28 | 60 | 124 | 284 | 316 | 412 | 444 | 476 => self.logic(op, kind),
            24 | 536 | 792 => self.shift(op, kind),
            26 | 922 | 954 => {
                self.read(op.d());
                self.asm.op(match kind {
                    26 => op::I32_CLZ,
                    922 => op::I32_EXTEND16,
                    _ => op::I32_EXTEND8,
                });
                self.write(op.a());
                self.record(op, op.a());
            }
            824 => {
                let by = op.b() as u32;
                // The carry tells that the number is negative and lost bits: then more
                // than the sign is left of these bits.
                self.read(op.d());
                self.asm.with(SIGN | ((1 << by) - 1), op::I32_AND);
                self.asm.with(SIGN, op::I32_GT_U);
                self.write(CA);
                self.read(op.d());
                self.asm.with(by, op::I32_SHR_S);
                self.write(op.a());
                self.record(op, op.a());
            }
            19 => self.read_conditions(op.d()),
            144 => self.write_conditions(op),
            339 | 467 if matches!(op.spr(), 8 | 9) => {
                let register = if op.spr() == 8 { LR } else { CTR };
                let (from, to) = if kind == 339 {
                    (register, op.d())
                } else {
                    (op.d(), register)
                };
                self.read(from);
                self.write(to);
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
                self.end_here();
            }
            _ if ends => self.interpret_branch(op.0, true),
            _ => self.interpret(op.0),
        }
    }

    fn logic(&mut self, op: &Op, kind: u32) {
        self.read(op.d());
        self.read(op.b());
        if matches!(kind, 60 | 412) {
            self.asm.with(u32::MAX, op::I32_XOR);
        }
        self.asm.op(match kind {
            28 | 60 | 476 => op::I32_AND,
            124 | 412 | 444 => op::I32_OR,
            _ => op::I32_XOR,
        });
        if matches!(kind, 124 | 284 | 476) {
            self.asm.with(u32::MAX, op::I32_XOR);
        }
        self.write(op.a());
        self.record(op, op.a());
    }

    /// Shifts by a register: from 32 on nothing is left, or only the sign.
    fn shift(&mut self, op: &Op, kind: u32) {
        let (s, b) = (self.hold(op.d()), self.hold(op.b()));
        if kind == 792 {
            let long = self.spare.long;
            self.asm.get(s);
            self.asm.op(op::I64_EXTEND_S);
            self.asm.get(b);
            self.asm.ops(&[op::I64_EXTEND_U, op::I64_SHR_S]);
            self.asm.tee(long);
            // It lost bits if the way back leads elsewhere.
            self.asm.get(b);
            self.asm.ops(&[op::I64_EXTEND_U, op::I64_SHL]);
            self.asm.get(s);
            self.asm.ops(&[op::I64_EXTEND_S, op::I64_NE]);
            self.asm.get(s);
            self.asm.with(31, op::I32_SHR_U);
            self.asm.op(op::I32_AND);
            self.write(CA);
            self.asm.get(long);
            self.asm.op(op::I32_WRAP);
        } else {
            self.asm.i32(0);
            self.asm.get(s);
            self.asm.get(b);
            self.asm.op(if kind == 24 {
                op::I32_SHL
            } else {
                op::I32_SHR_U
            });
            self.asm.get(b);
            self.asm.with(32, op::I32_AND);
            self.asm.op(op::SELECT);
        }
        self.write(op.a());
        self.record(op, op.a());
    }

    fn arithmetic(&mut self, op: &Op, kind: u32) {
        let a = self.hold(op.a());
        let one = matches!(kind, 104 | 200 | 202 | 232 | 234);
        let b = if one { a } else { self.hold(op.b()) };
        let (word, long) = (self.spare.word, self.spare.long);
        let asm = &mut self.asm;
        match kind {
            235 | 266 => {
                asm.get(a);
                asm.get(b);
                asm.op(if kind == 266 {
                    op::I32_ADD
                } else {
                    op::I32_MUL
                });
            }
            8 | 40 => {
                if kind == 8 {
                    asm.get(b);
                    asm.get(a);
                    asm.op(op::I32_GE_U);
                    asm.set(word);
                }
                asm.get(b);
                asm.get(a);
                asm.op(op::I32_SUB);
            }
            10 => {
                asm.get(a);
                asm.get(b);
                asm.op(op::I32_ADD);
                asm.get(a);
                asm.op(op::I32_LT_U);
                asm.set(word);
                asm.get(a);
                asm.get(b);
                asm.op(op::I32_ADD);
            }
            104 => {
                asm.i32(0);
                asm.get(a);
                asm.op(op::I32_SUB);
            }
            136 | 138 | 200 | 202 | 232 | 234 => {
                asm.get(a);
                if matches!(kind, 136 | 200 | 232) {
                    asm.with(u32::MAX, op::I32_XOR);
                }
                asm.op(op::I64_EXTEND_U);
                match kind {
                    136 | 138 => asm.get(b),
                    200 | 202 => asm.i32(0),
                    _ => asm.i32(u32::MAX),
                }
                asm.ops(&[op::I64_EXTEND_U, op::I64_ADD]);
                self.read(CA);
                let asm = &mut self.asm;
                asm.ops(&[op::I64_EXTEND_U, op::I64_ADD]);
                asm.tee(long);
                asm.i64(32);
                asm.ops(&[op::I64_SHR_U, op::I32_WRAP]);
                asm.set(word);
                asm.get(long);
                asm.op(op::I32_WRAP);
            }
            11 | 75 => {
                let extend = if kind == 11 {
                    op::I64_EXTEND_U
                } else {
                    op::I64_EXTEND_S
                };
                asm.get(a);
                asm.op(extend);
                asm.get(b);
                asm.op(extend);
                asm.op(op::I64_MUL);
                asm.i64(32);
                asm.ops(&[op::I64_SHR_U, op::I32_WRAP]);
            }
            459 => {
                // Divided by 0 gives 0.
                asm.get(b);
                asm.if_(Hint::Often, Some(Kind::I32));
                asm.get(a);
                asm.get(b);
                asm.op(op::I32_DIV_U);
                asm.else_();
                asm.i32(0);
                asm.end();
            }
            _ => {
                // Divided by 0, or the one quotient that does not fit: only the sign.
                asm.get(b);
                asm.op(op::I32_EQZ);
                asm.get(a);
                asm.with(SIGN, op::I32_EQ);
                asm.get(b);
                asm.with(u32::MAX, op::I32_EQ);
                asm.ops(&[op::I32_AND, op::I32_OR]);
                asm.if_(Hint::Seldom, Some(Kind::I32));
                asm.get(a);
                asm.with(31, op::I32_SHR_S);
                asm.else_();
                asm.get(a);
                asm.get(b);
                asm.op(op::I32_DIV_S);
                asm.end();
            }
        }
        self.write(op.d());
        if matches!(kind, 8 | 10 | 136 | 138 | 200 | 202 | 232 | 234) {
            self.asm.get(word);
            self.write(CA);
        }
        self.record(op, op.d());
    }
}

fn is_arithmetic(kind: u32) -> bool {
    matches!(
        kind,
        8 | 10 | 11 | 40 | 75 | 104 | 136 | 138 | 200 | 202 | 232 | 234 | 235 | 266 | 459 | 491
    )
}
