//! Code for what seldom happens: slow accesses, and what the interpreter does.

use std::mem::offset_of;

use super::arithmetic::Alu;
use super::asm::{Cond, Hole};
use super::stubs::{field, AT, CYCLES, VALUE};
use super::translate::{Goal, Held, Translator};
use crate::cpu::{msr, Cpu};
use crate::jit::regs::Reg;

/// Where the value of a slow access lies.
#[derive(Clone, Copy)]
pub(super) enum Holds {
    /// In `VALUE`.
    Value,
    Integer(Reg),
}

/// Code for what seldom happens, put after the block.
pub(super) enum Cold {
    /// A branch out of the middle.
    Exit {
        hole: Hole,
        changed: Held,
        cycles: u32,
        goal: Goal,
        pc: u32,
    },
    /// An access that is not in main memory.
    Slow {
        hole: Hole,
        back: usize,
        write: bool,
        size: usize,
        holds: Holds,
        next: u32,
        cycles: u32,
    },
    /// The interpreter runs the instruction, then the block goes on. Only the registers
    /// that the instruction reads or writes go through memory for that; `AT` is lost.
    Lend {
        holes: Vec<Hole>,
        back: usize,
        gives: Held,
        takes: Held,
        code: u32,
        pc: u32,
        cycles: u32,
    },
    /// The interpreter runs the instruction and the block ends.
    Last {
        hole: Hole,
        changed: Held,
        code: u32,
        pc: u32,
        cycles: u32,
    },
    /// `stfs` of a number that is no single; both numbers of a register for `pair`.
    Cut {
        holes: Vec<Hole>,
        back: usize,
        from: Reg,
        pair: bool,
    },
}

impl Translator<'_> {
    /// Tells Rust where the program is, before a call out of the block.
    fn tell(&mut self, pc: u32, cycles: u32) {
        self.asm.store_const(field(offset_of!(Cpu, pc)), pc);
        self.asm.store_const(CYCLES, cycles);
    }

    fn call_execute(&mut self, code: u32, pc: u32, cycles: u32) {
        self.tell(pc, cycles);
        self.asm.set(AT, code);
        self.asm.call(self.stubs.execute);
    }

    /// Lets the interpreter run an instruction that always goes on after itself.
    pub(super) fn interpret(&mut self, code: u32) {
        self.write_back();
        self.call_execute(code, self.pc, self.cycles());
        self.integers.forget();
        self.floats.forget();
        self.formats_checked = 0;
    }

    /// Lets the interpreter run an instruction that may go elsewhere.
    pub(super) fn interpret_branch(&mut self, code: u32, ends: bool) {
        self.interpret(code);
        let goal = Goal::Field(offset_of!(Cpu, pc));
        if ends {
            return self.exit(goal, self.cycles());
        }
        let next = self.pc.wrapping_add(4);
        self.asm
            .alu_const(Alu::Cmp, field(offset_of!(Cpu, pc)), next);
        let hole = self.asm.jump_if(Cond::NotEqual);
        self.exit_if(hole, goal);
    }

    pub(super) fn exit_if(&mut self, hole: Hole, goal: Goal) {
        let (changed, cycles) = (self.changed(), self.cycles());
        self.cold.push(Cold::Exit {
            hole,
            changed,
            cycles,
            goal,
            pc: self.pc,
        });
    }

    /// The interpreter runs instruction `code` instead of what lies between `holes` and
    /// here. It reads `gives` and writes `takes`.
    pub(super) fn lend_if(&mut self, holes: Vec<Hole>, code: u32, gives: Held, takes: Held) {
        self.cold.push(Cold::Lend {
            holes,
            back: self.asm.here(),
            gives,
            takes,
            code,
            pc: self.pc,
            cycles: self.cycles(),
        });
    }

    pub(super) fn check_fpu(&mut self, code: u32) {
        self.fpu_checked = true;
        // The second byte of the four.
        let place = field(offset_of!(Cpu, msr) + 1);
        self.asm.test_byte_const(place, (msr::FP >> 8) as u8);
        let hole = self.asm.jump_if(Cond::Equal);
        self.cold.push(Cold::Last {
            hole,
            changed: self.changed(),
            code,
            pc: self.pc,
            cycles: self.cycles(),
        });
    }

    pub(super) fn finish_cold(&mut self) {
        for cold in std::mem::take(&mut self.cold) {
            match cold {
                Cold::Exit {
                    hole,
                    changed,
                    cycles,
                    goal,
                    pc,
                } => {
                    self.asm.fill_here(hole);
                    self.store(&changed);
                    self.pc = pc;
                    self.exit(goal, cycles);
                }
                Cold::Slow {
                    hole,
                    back,
                    write,
                    size,
                    holds,
                    next,
                    cycles,
                } => {
                    self.asm.fill_here(hole);
                    if write {
                        if let Holds::Integer(reg) = holds {
                            self.asm.mov(VALUE, reg);
                        }
                        self.asm.turn(size, VALUE);
                    }
                    self.tell(next, cycles);
                    if write {
                        self.asm.call(self.stubs.writes[size]);
                    } else {
                        self.asm.call(self.stubs.reads[size]);
                        self.asm.turn(size, VALUE);
                        if let Holds::Integer(reg) = holds {
                            self.asm.mov(reg, VALUE);
                        }
                    }
                    self.back_to(back);
                }
                Cold::Lend {
                    holes,
                    back,
                    gives,
                    takes,
                    code,
                    pc,
                    cycles,
                } => {
                    for hole in holes {
                        self.asm.fill_here(hole);
                    }
                    self.store(&gives);
                    self.tell(pc, cycles);
                    self.asm.set(AT, code);
                    self.asm.call(self.stubs.lend);
                    self.load(&takes);
                    self.back_to(back);
                }
                Cold::Last {
                    hole,
                    changed,
                    code,
                    pc,
                    cycles,
                } => {
                    self.asm.fill_here(hole);
                    self.store(&changed);
                    self.call_execute(code, pc, cycles);
                    self.exit(Goal::Field(offset_of!(Cpu, pc)), cycles);
                }
                Cold::Cut {
                    holes,
                    back,
                    from,
                    pair,
                } => {
                    for hole in holes {
                        self.asm.fill_here(hole);
                    }
                    if pair {
                        self.asm.mov_pair(0, from);
                        self.asm.call(self.stubs.cut_pair);
                    } else {
                        self.asm.double_of(VALUE, from);
                        self.asm.call(self.stubs.cut);
                    }
                    self.back_to(back);
                }
            }
        }
    }

    fn back_to(&mut self, back: usize) {
        self.asm.jump(self.asm.base + back);
    }

    /// The end of an access that began with `check`. The value is as in a register of the
    /// console, not in memory's order.
    pub(super) fn slow(&mut self, hole: Hole, write: bool, size: usize, holds: Holds) {
        self.cold.push(Cold::Slow {
            hole,
            back: self.asm.here(),
            write,
            size,
            holds,
            next: self.pc.wrapping_add(4),
            cycles: self.cycles(),
        });
    }
}
