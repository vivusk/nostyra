//! Comparisons, condition fields and branches.

use std::mem::offset_of;

use super::arithmetic::{Alu, Shift};
use super::asm::{Cond, Hole, Place, RAX, RCX, RDX};
use super::stubs::{field, AT, PLACE};
use super::translate::{Goal, Translator};
use crate::cpu::Cpu;
use crate::interp::Op;
use crate::jit::regs::Reg;

/// How two integers were compared.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Compared {
    Signed,
    Unsigned,
}

/// A condition field.
pub(super) fn condition(number: usize) -> Place {
    field(offset_of!(Cpu, cr) + number)
}

/// The mask of a condition bit in its field.
pub(super) fn condition_bit(bit: usize) -> u8 {
    8 >> (bit % 4)
}

impl Translator<'_> {
    /// Writes condition field `number` from the flags of a comparison just made, and
    /// leaves these as they are.
    pub(super) fn set_field(&mut self, number: usize, kind: Compared) {
        let (greater, less) = match kind {
            Compared::Signed => (Cond::Greater, Cond::Less),
            Compared::Unsigned => (Cond::Above, Cond::Below),
        };
        let asm = &mut self.asm;
        // Two, four or eight, and the summary overflow.
        asm.zero_byte(RCX, field(offset_of!(Cpu, so)));
        asm.lea(RAX, Place::At(RCX, 2));
        asm.lea(PLACE, Place::At(RCX, 4));
        asm.lea(RCX, Place::At(RCX, 8));
        asm.mov_if(greater, RAX, PLACE);
        asm.mov_if(less, RAX, RCX);
        asm.store(0, condition(number), RAX);
        self.flags = Some((number, kind, self.asm.here()));
    }

    /// Condition field 0 for a result, if the instruction wants it.
    pub(super) fn record(&mut self, op: &Op, value: Reg) {
        if op.rc() {
            self.asm.test(value, value);
            self.set_field(0, Compared::Signed);
        }
    }

    /// A jump if condition bit `bit` is `wanted`.
    fn jump_condition(&mut self, bit: usize, wanted: bool) -> Hole {
        use Compared::*;
        if let Some((number, kind, at)) = self.flags {
            let cond = match (bit % 4, kind) {
                (0, Signed) => Some(Cond::Less),
                (0, Unsigned) => Some(Cond::Below),
                (1, Signed) => Some(Cond::Greater),
                (1, Unsigned) => Some(Cond::Above),
                (2, _) => Some(Cond::Equal),
                _ => None,
            };
            if let Some(cond) = cond.filter(|_| number == bit / 4 && at == self.asm.here()) {
                let hole = self.asm.jump_if(if wanted { cond } else { cond.not() });
                // The jump leaves the flags alone.
                self.flags = Some((number, kind, self.asm.here()));
                return hole;
            }
        }
        self.asm
            .test_byte_const(condition(bit / 4), condition_bit(bit));
        self.asm
            .jump_if(if wanted { Cond::NotEqual } else { Cond::Equal })
    }

    /// `bc`, `bclr`, `bcctr`.
    pub(super) fn conditional(&mut self, op: &Op, goal: Goal, ends: bool) {
        let how = op.d() as u32;
        if op.rc() && matches!(goal, Goal::Field(_)) {
            return self.interpret_branch(op.0, ends);
        }
        if op.rc() {
            self.set_link();
        }
        if ends {
            self.write_back();
            return self.exit(goal, self.cycles());
        }
        let mut stays = None;
        if how & 4 == 0 {
            let ctr = field(offset_of!(Cpu, ctr));
            self.asm.alu_const(Alu::Sub, ctr, 1);
            let goes = if how & 2 != 0 {
                Cond::Equal
            } else {
                Cond::NotEqual
            };
            if how & 16 != 0 {
                let hole = self.asm.jump_if(goes);
                return self.exit_if(hole, goal);
            }
            stays = Some(self.asm.jump_if(goes.not()));
        }
        let hole = self.jump_condition(op.a(), how & 8 != 0);
        self.exit_if(hole, goal);
        if let Some(stays) = stays {
            self.asm.fill_here(stays);
        }
    }

    fn set_link(&mut self) {
        let next = self.pc.wrapping_add(4);
        self.asm.store_const(field(offset_of!(Cpu, lr)), next);
    }

    pub(super) fn unconditional(&mut self, code: u32) {
        let to = ((code & 0x03FF_FFFC) << 6) as i32 >> 6;
        let base = if code & 2 != 0 { 0 } else { self.pc };
        if code & 1 != 0 {
            self.set_link();
        }
        self.write_back();
        self.exit(Goal::Known(base.wrapping_add(to as u32)), self.cycles());
    }

    /// Logic between condition bits.
    pub(super) fn condition_logic(&mut self, op: &Op, kind: u32) {
        let (goal, mask) = (condition(op.d() / 4), condition_bit(op.d()));
        let asm = &mut self.asm;
        // The usual ways to set and clear a bit.
        if op.a() == op.b() && kind == 289 {
            return asm.alu_byte_const(Alu::Or, goal, mask);
        }
        if op.a() == op.b() && kind == 193 {
            return asm.alu_byte_const(Alu::And, goal, !mask);
        }
        for (to, bit) in [(RAX, op.a()), (RDX, op.b())] {
            asm.zero_byte(to, condition(bit / 4));
            asm.shift_const(Shift::Right, to, 3 - bit as u32 % 4);
        }
        if matches!(kind, 129 | 417) {
            asm.not(RDX);
        }
        let what = match kind {
            129 | 225 | 257 => Alu::And,
            193 | 289 => Alu::Xor,
            _ => Alu::Or,
        };
        asm.alu(what, RAX, RDX);
        if matches!(kind, 33 | 225 | 289) {
            asm.not(RAX);
        }
        asm.alu_const(Alu::And, RAX, 1);
        asm.shift_const(Shift::Left, RAX, 3 - op.d() as u32 % 4);
        asm.zero_byte(AT, goal);
        asm.alu_const(Alu::And, AT, u32::from(!mask));
        asm.alu(Alu::Or, AT, RAX);
        asm.store(0, goal, AT);
    }
}
