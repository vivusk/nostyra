//! Comparisons, condition fields and branches. A comparison is only noted: most are looked
//! at once, by the next branch, and overwritten by the next comparison.

use std::mem::offset_of;

use super::asm::{op, Access, Hint, Kind, Local};
use super::translate::{Goal, Translator, CTR, LR};
use crate::cpu::{Cpu, EQ, GT, LT, SO};
use crate::interp::Op;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum How {
    Signed,
    Unsigned,
    Float,
}

/// The second operand of a comparison.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum With {
    Local(Local),
    Number(u32),
}

/// Two values that were compared. The variables are the condition field's own.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Compare {
    how: How,
    a: Local,
    b: With,
}

fn condition(number: usize) -> usize {
    offset_of!(Cpu, cr) + number
}

/// The mask of a condition bit in its field.
fn mask(bit: usize) -> u32 {
    8 >> (bit % 4)
}

impl Translator<'_> {
    /// Condition field `number` gets what comes out of comparing the integer on the stack
    /// with a register or a number.
    pub(super) fn compare(&mut self, number: usize, how: How, register: Option<usize>, b: u32) {
        let a = self.compared_local(number, 0, Kind::I32);
        self.asm.set(a);
        let b = match register {
            Some(register) => {
                let local = self.compared_local(number, 1, Kind::I32);
                self.read(register);
                self.asm.set(local);
                With::Local(local)
            }
            None => With::Number(b),
        };
        self.fields[number] = Some(Compare { how, a, b });
    }

    /// Condition field `number` and the status get the comparison of two doubles on the
    /// stack.
    pub(super) fn compare_doubles(&mut self, number: usize) {
        let a = self.compared_local(number, 2, Kind::F64);
        let b = self.compared_local(number, 3, Kind::F64);
        // The status may still tell of an earlier comparison with these variables; it
        // forgets that one.
        self.asm.set(b);
        self.asm.set(a);
        let compare = Compare {
            how: How::Float,
            a,
            b: With::Local(b),
        };
        self.fields[number] = Some(compare);
        self.status = Some(compare);
    }

    fn compared_local(&mut self, number: usize, which: usize, kind: Kind) -> Local {
        *self.compared[number][which].get_or_insert_with(|| self.asm.local(kind))
    }

    /// Condition field 0 for the result in register `number`, if the instruction wants it.
    pub(super) fn record(&mut self, op: &Op, number: usize) {
        if op.rc() {
            self.read(number);
            self.compare(0, How::Signed, None, 0);
        }
    }

    fn operands(&mut self, compare: Compare) {
        self.asm.get(compare.a);
        match compare.b {
            With::Local(b) => self.asm.get(b),
            With::Number(b) => self.asm.i32(b),
        }
    }

    /// Whether the first was less, greater or equal: the bits of `LT`, `GT` and `EQ`.
    fn relation(&mut self, compare: Compare, bit: u8) {
        self.operands(compare);
        self.asm.op(match (bit, compare.how) {
            (LT, How::Signed) => op::I32_LT_S,
            (LT, How::Unsigned) => op::I32_LT_U,
            (LT, How::Float) => op::F64_LT,
            (GT, How::Signed) => op::I32_GT_S,
            (GT, How::Unsigned) => op::I32_GT_U,
            (GT, How::Float) => op::F64_GT,
            (_, How::Float) => op::F64_EQ,
            _ => op::I32_EQ,
        });
    }

    /// Puts the condition field on the stack that a comparison gives.
    fn result(&mut self, compare: Compare) {
        self.asm.i32(u32::from(LT));
        self.asm.i32(u32::from(GT));
        self.asm.i32(u32::from(EQ));
        if compare.how == How::Float {
            self.asm.i32(u32::from(SO));
            self.relation(compare, EQ);
            self.asm.op(op::SELECT);
        }
        self.relation(compare, GT);
        self.asm.op(op::SELECT);
        self.relation(compare, LT);
        self.asm.op(op::SELECT);
        if compare.how != How::Float {
            self.load_field(Access::I32Load8, offset_of!(Cpu, so));
            self.asm.op(op::I32_OR);
        }
    }

    fn store_condition(&mut self, number: usize) {
        if let Some(compare) = self.fields[number] {
            self.store_field(Access::I32Store8, condition(number), |t| t.result(compare));
        }
    }

    /// Writes everything that is only noted, and leaves the notes as they are.
    pub(super) fn store_conditions(&mut self) {
        for number in 0..8 {
            self.store_condition(number);
        }
        if let Some(compare) = self.status {
            let status = offset_of!(Cpu, fpscr);
            self.store_field(Access::I32Store, status, |t| {
                t.load_field(Access::I32Load, status);
                t.asm.with(!0xF000, op::I32_AND);
                t.result(compare);
                t.asm.with(12, op::I32_SHL);
                t.asm.op(op::I32_OR);
            });
        }
    }

    /// Brings a field into the console's state, for what reads it there.
    fn settle_condition(&mut self, number: usize) {
        self.store_condition(number);
        self.fields[number] = None;
    }

    /// Puts something other than 0 on the stack if condition bit `bit` is `wanted`.
    fn condition_is(&mut self, bit: usize, wanted: bool) {
        let which = mask(bit) as u8;
        match self.fields[bit / 4] {
            Some(compare) if which != SO => {
                self.relation(compare, which);
                if !wanted {
                    self.asm.op(op::I32_EQZ);
                }
            }
            _ => {
                self.settle_condition(bit / 4);
                self.load_field(Access::I32Load8, condition(bit / 4));
                self.asm.with(mask(bit), op::I32_AND);
                self.asm
                    .with(0, if wanted { op::I32_NE } else { op::I32_EQ });
            }
        }
    }

    /// `bc`, `bclr`, `bcctr`.
    pub(super) fn conditional(&mut self, op: &Op, goal: Goal, ends: bool) {
        let how = op.d() as u32;
        if op.rc() && matches!(goal, Goal::Word(LR)) {
            return self.interpret_branch(op.0, ends);
        }
        if op.rc() {
            self.set_link();
        }
        if ends {
            return self.exit(goal, self.cycles());
        }
        let counts = how & 4 == 0;
        if counts {
            self.read(CTR);
            self.asm.with(1, op::I32_SUB);
            self.write(CTR);
            self.read(CTR);
            self.asm
                .with(0, if how & 2 != 0 { op::I32_EQ } else { op::I32_NE });
        }
        if how & 16 == 0 {
            self.condition_is(op.a(), how & 8 != 0);
            if counts {
                self.asm.op(op::I32_AND);
            }
        }
        self.asm.if_(Hint::None, None);
        self.exit(goal, self.cycles());
        self.asm.end();
    }

    fn set_link(&mut self) {
        self.asm.i32(self.pc.wrapping_add(4));
        self.write(LR);
    }

    pub(super) fn unconditional(&mut self, code: u32) {
        let to = ((code & 0x03FF_FFFC) << 6) as i32 >> 6;
        let base = if code & 2 != 0 { 0 } else { self.pc };
        if code & 1 != 0 {
            self.set_link();
        }
        self.exit(Goal::Known(base.wrapping_add(to as u32)), self.cycles());
    }

    pub(super) fn move_condition(&mut self, op: &Op) {
        let (to, from) = (op.d() >> 2, op.a() >> 2);
        self.settle_condition(from);
        self.fields[to] = None;
        self.store_field(Access::I32Store8, condition(to), |t| {
            t.load_field(Access::I32Load8, condition(from));
        });
    }

    /// Logic between condition bits.
    pub(super) fn condition_logic(&mut self, op: &Op, kind: u32) {
        let (goal, bit) = (op.d() / 4, mask(op.d()));
        for number in [goal, op.a() / 4, op.b() / 4] {
            self.settle_condition(number);
        }
        let place = condition(goal);
        self.asm.get(super::asm::CPU);
        self.load_field(Access::I32Load8, place);
        // The usual ways to set and clear a bit.
        let same = op.a() == op.b();
        if same && kind == 289 {
            self.asm.with(bit, op::I32_OR);
        } else if same && kind == 193 {
            self.asm.with(!bit, op::I32_AND);
        } else {
            self.asm.with(!bit, op::I32_AND);
            for from in [op.a(), op.b()] {
                self.load_field(Access::I32Load8, condition(from / 4));
                self.asm.with(3 - from as u32 % 4, op::I32_SHR_U);
            }
            if matches!(kind, 129 | 417) {
                self.asm.with(u32::MAX, op::I32_XOR);
            }
            self.asm.op(match kind {
                129 | 225 | 257 => op::I32_AND,
                193 | 289 => op::I32_XOR,
                _ => op::I32_OR,
            });
            if matches!(kind, 33 | 225 | 289) {
                self.asm.with(u32::MAX, op::I32_XOR);
            }
            self.asm.with(1, op::I32_AND);
            self.asm.with(3 - op.d() as u32 % 4, op::I32_SHL);
            self.asm.op(op::I32_OR);
        }
        self.asm.access(Access::I32Store8, place as u32, true);
    }

    /// `mfcr`.
    pub(super) fn read_conditions(&mut self, d: usize) {
        for number in 0..8 {
            self.settle_condition(number);
        }
        self.load_field(Access::I32Load8, condition(0));
        for number in 1..8 {
            self.asm.with(4, op::I32_SHL);
            self.load_field(Access::I32Load8, condition(number));
            self.asm.op(op::I32_OR);
        }
        self.write(d);
    }

    /// `mtcrf`.
    pub(super) fn write_conditions(&mut self, op: &Op) {
        let s = self.hold(op.d());
        for i in (0..8).filter(|i| op.0 >> 12 >> (7 - i) & 1 != 0) {
            self.fields[i] = None;
            self.store_field(Access::I32Store8, condition(i), |t| {
                t.asm.get(s);
                t.asm.with(28 - 4 * i as u32, op::I32_SHR_U);
                t.asm.with(15, op::I32_AND);
            });
        }
    }
}
