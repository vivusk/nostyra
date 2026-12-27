//! Translates a block of the console's code. What is rare is left to the interpreter.

use std::mem::offset_of;

use super::arithmetic::{Alu, Shift};
use super::asm::{Asm, Cond, Place, RAX, RSI};
use super::cold::Cold;
use super::conditions::Compared;
use super::stubs::{field, ram_at, Stubs, AT, CODE, PLACE, TABLE};
use super::ALIGNMENT;
use crate::blocks::{ends_block, LONGEST};
use crate::console::{Console, CYCLES_PER_INSTRUCTION};
use crate::cpu::Cpu;
use crate::interp::needs_fpu;
use crate::jit::regs::{Reg, Regs};
use crate::jit::{entries, Block, MORE_BIT, WITHIN};
use crate::model::Model;

/// Registers that blocks may use for the console's.
const INTEGERS: &[Reg] = &[RSI, 7, 8, 9, 10, 11, 12, 13, 14, 15];
const FLOATS: &[Reg] = &[2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

/// Registers of the console with their places here: integers, then floating point.
pub(super) type Held = (Vec<(usize, Reg)>, Vec<(usize, Reg)>);

/// The handlers of exceptions lie below.
const HANDLERS: u32 = 0x3000;

#[derive(Clone, Copy)]
pub(super) enum Goal {
    Known(u32),
    /// A field of the processor's state: the link or count register, or `pc`.
    Field(usize),
}

pub struct Translator<'a> {
    pub(super) asm: Asm,
    pub(super) console: &'a Console,
    pub(super) stubs: &'a Stubs,
    known: &'a dyn Fn(u32) -> Option<usize>,
    start: u32,
    pub(super) pc: u32,
    /// Instructions up to and with the present one.
    count: u32,
    pub(super) integers: Regs,
    pub(super) floats: Regs,
    /// The condition field that this machine's flags still tell of, and where in the code.
    /// Nearly every instruction changes the flags: they count at this very place only.
    pub(super) flags: Option<(usize, Compared, usize)>,
    pub(super) cold: Vec<Cold>,
    links: Vec<(u32, usize)>,
    pub(super) fpu_checked: bool,
    /// Formats of quantized numbers that this block has looked at, as bits.
    pub(super) formats_checked: u32,
}

pub(super) fn gpr(number: usize) -> Place {
    field(offset_of!(Cpu, gpr) + 4 * number)
}

fn ps(number: usize) -> Place {
    field(offset_of!(Cpu, ps) + 16 * number)
}

impl<'a> Translator<'a> {
    pub fn new(
        console: &'a Console,
        stubs: &'a Stubs,
        known: &'a dyn Fn(u32) -> Option<usize>,
        base: usize,
    ) -> Self {
        Self {
            asm: Asm::new(base),
            console,
            stubs,
            known,
            start: console.cpu.pc,
            pc: console.cpu.pc,
            count: 0,
            integers: Regs::new(INTEGERS),
            floats: Regs::new(FLOATS),
            flags: None,
            cold: Vec::new(),
            links: Vec::new(),
            fpu_checked: false,
            formats_checked: 0,
        }
    }

    /// The block at the console's program counter, or nothing outside memory.
    pub fn block(mut self) -> Option<Block> {
        self.check_handler();
        loop {
            let Some(code) = self.console.code_at(self.pc) else {
                if self.count == 0 {
                    return None;
                }
                self.write_back();
                self.exit(Goal::Known(self.pc), self.cycles());
                break;
            };
            self.count += 1;
            if needs_fpu(code) && !self.fpu_checked {
                self.check_fpu(code);
            }
            let ends = ends_block(code);
            self.instruction(code, ends);
            self.integers.unpin();
            self.floats.unpin();
            self.pc = self.pc.wrapping_add(4);
            if ends {
                break;
            }
            if self.count == LONGEST {
                self.write_back();
                self.exit(Goal::Known(self.pc), self.cycles());
                break;
            }
        }
        self.finish_cold();
        self.asm.align(ALIGNMENT);
        Some(Block {
            code: self.asm.code,
            links: self.links,
            length: self.count,
        })
    }

    /// Games may replace the handlers of exceptions without telling the caches. The first
    /// word of a handler is looked at each time.
    fn check_handler(&mut self) {
        let at = self.start & 0x3FFF_FFFF;
        if at >= HANDLERS {
            return;
        }
        let Some(word) = self.console.code_at(self.start) else {
            return;
        };
        self.asm.alu_const(Alu::Cmp, ram_at(at), word.swap_bytes());
        let right = self.asm.jump_if(Cond::Equal);
        self.asm.set(AT, self.start);
        self.asm.jump(self.stubs.stale);
        self.asm.fill_here(right);
    }

    pub(super) fn cycles(&self) -> u32 {
        self.count * CYCLES_PER_INSTRUCTION as u32
    }

    // Registers. None of these changes the flags.

    pub(super) fn read(&mut self, number: usize) -> Reg {
        self.integer(number, true, false)
    }

    pub(super) fn write(&mut self, number: usize) -> Reg {
        self.integer(number, false, true)
    }

    pub(super) fn change(&mut self, number: usize) -> Reg {
        self.integer(number, true, true)
    }

    fn integer(&mut self, number: usize, load: bool, write: bool) -> Reg {
        let given = self.integers.take(number, load, write);
        if let Some((old, reg)) = given.store {
            self.asm.store(2, gpr(old), reg);
        }
        if given.load {
            self.asm.mov(given.reg, gpr(number));
        }
        given.reg
    }

    pub(super) fn float(&mut self, number: usize, load: bool, write: bool) -> Reg {
        let given = self.floats.take(number, load, write);
        if let Some((old, reg)) = given.store {
            self.asm.store_pair(ps(old), reg);
        }
        if given.load {
            self.asm.load_pair(given.reg, ps(number));
        }
        given.reg
    }

    /// The integer registers from `first` on that have a place already.
    pub(super) fn held_from(&self, first: usize) -> Vec<(usize, Reg)> {
        let mut held = self.integers.all();
        held.retain(|(number, _)| *number >= first);
        held
    }

    pub(super) fn changed(&self) -> Held {
        (self.integers.changed(), self.floats.changed())
    }

    pub(super) fn store(&mut self, (integers, floats): &Held) {
        for &(number, reg) in integers {
            self.asm.store(2, gpr(number), reg);
        }
        for &(number, reg) in floats {
            self.asm.store_pair(ps(number), reg);
        }
    }

    pub(super) fn load(&mut self, (integers, floats): &Held) {
        for &(number, reg) in integers {
            self.asm.mov(reg, gpr(number));
        }
        for &(number, reg) in floats {
            self.asm.load_pair(reg, ps(number));
        }
    }

    pub(super) fn write_back(&mut self) {
        let changed = self.changed();
        self.store(&changed);
    }

    // Ways out.

    /// Leaves the block; everything is written back. `Field` goals are looked up.
    pub(super) fn exit(&mut self, goal: Goal, cycles: u32) {
        let slice = field(offset_of!(Cpu, slice));
        match goal {
            Goal::Field(place) => {
                self.asm.mov(AT, field(place));
                self.asm.alu_const(Alu::And, AT, !3);
                self.asm.alu_const(Alu::Sub, slice, cycles);
                self.look_up();
            }
            Goal::Known(goal) => {
                self.asm.alu_const(Alu::Sub, slice, cycles);
                let more = self.asm.jump_if(Cond::Greater);
                self.asm.set(AT, goal);
                self.asm.jump(self.stubs.leave);
                if goal == self.start && self.console.waits(self.start, self.pc) {
                    self.asm.fill_here(more);
                    self.asm.set(AT, goal);
                    self.asm.jump(self.stubs.wait);
                } else if let Some(at) = self.goal(goal) {
                    self.asm.fill(more, at);
                } else {
                    // Until the goal exists, this jump leads to the next instruction.
                    self.links.push((goal, more.0));
                }
            }
        }
    }

    /// Ends the block and gives the console a look at things, with or without time left.
    pub(super) fn leave(&mut self) {
        let slice = field(offset_of!(Cpu, slice));
        self.asm.alu_const(Alu::Sub, slice, self.cycles());
        self.asm.set(AT, self.pc.wrapping_add(4));
        self.asm.jump(self.stubs.leave);
    }

    fn goal(&self, pc: u32) -> Option<usize> {
        if pc == self.start {
            Some(self.asm.base)
        } else {
            (self.known)(pc)
        }
    }

    /// Goes on at the address in `AT` if there is time left (flags) and a block.
    fn look_up(&mut self) {
        let over = self.asm.jump_if(Cond::NotGreater);
        // An entry has four bytes, as an instruction of the console.
        const _: () = assert!(size_of::<u32>() == 4);
        self.asm.mov(RAX, AT);
        match self.console.hw.model {
            Model::GameCube => {
                let within = (entries(Model::GameCube) as u32 - 1) << 2;
                self.asm.alu_const(Alu::And, RAX, within);
            }
            Model::Wii => {
                self.asm.alu_const(Alu::And, RAX, WITHIN);
                self.asm.mov(PLACE, AT);
                self.asm.alu_const(Alu::And, PLACE, MORE_BIT);
                self.asm.shift_x_const(Shift::Right, PLACE, 2);
                self.asm.alu(Alu::Or, RAX, PLACE);
            }
        }
        self.asm.mov_x(PLACE, TABLE);
        self.asm.mov(RAX, Place::Sum(PLACE, RAX, 0));
        self.asm.alu_x(Alu::Add, RAX, CODE);
        self.asm.jump_reg(RAX);
        self.asm.fill_here(over);
        self.asm.jump(self.stubs.leave);
    }
}
