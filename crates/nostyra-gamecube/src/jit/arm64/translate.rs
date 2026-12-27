//! Translates a block of the console's code. What is rare is left to the interpreter.

use std::mem::offset_of;

use super::asm::{Asm, Cond, Hole, ZR};
use super::stubs::{Stubs, AT, CODE, CPU, LIMIT, RAM, SLICE, TABLE, TWO, VALUE, WHERE};
use crate::blocks::{ends_block, LONGEST};
use crate::console::{Console, CYCLES_PER_INSTRUCTION};
use crate::cpu::{msr, Cpu};
use crate::interp::{needs_fpu, Op};
use crate::jit::regs::{Reg, Regs};
use crate::jit::Block;
use crate::model::Model;

/// Registers that blocks may use for the console's.
const INTEGERS: &[Reg] = &[3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 26, 27, 28];
const FLOATS: &[Reg] = &[
    3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27,
    28, 29, 30, 31,
];

/// What this machine's flags say about a condition field right now.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Compared {
    Signed,
    Unsigned,
    Float,
}

/// Registers to write back: number and place, integers then floating point.
type Changed = (Vec<(usize, Reg)>, Vec<(usize, Reg)>);

/// The handlers of exceptions lie below.
const HANDLERS: u32 = 0x3000;

/// Where the value of a slow access lies.
#[derive(Clone, Copy)]
pub(super) enum Holds {
    /// In `VALUE` already.
    Value,
    Integer(Reg),
    Single(Reg),
    Double(Reg),
}

/// Code for what seldom happens, put after the block.
pub(super) enum Cold {
    /// A branch out of the middle.
    Exit {
        hole: Hole,
        changed: Changed,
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
    /// The interpreter runs the instruction, then the block goes on.
    Resume {
        holes: Vec<Hole>,
        back: usize,
        changed: Changed,
        all: Changed,
        code: u32,
        pc: u32,
        cycles: u32,
    },
    /// The interpreter runs the instruction and the block ends.
    Last {
        hole: Hole,
        changed: Changed,
        code: u32,
        pc: u32,
        cycles: u32,
    },
}

#[derive(Clone, Copy)]
pub(super) enum Goal {
    Known(u32),
    /// A field of the processor's state: the link or count register, or `pc`.
    Field(usize),
}

pub struct Translator<'a> {
    pub(super) asm: Asm,
    pub(super) console: &'a Console,
    stubs: &'a Stubs,
    known: &'a dyn Fn(u32) -> Option<usize>,
    /// Where the block will lie.
    base: usize,
    start: u32,
    pub(super) pc: u32,
    /// Instructions up to and with the present one.
    count: u32,
    integers: Regs,
    floats: Regs,
    pub(super) flags: Option<(usize, Compared)>,
    pub(super) cold: Vec<Cold>,
    links: Vec<(u32, usize)>,
    fpu_checked: bool,
    pub(super) formats_checked: u32,
}

pub(super) fn gpr(number: usize) -> usize {
    offset_of!(Cpu, gpr) + 4 * number
}

pub(super) fn ps(number: usize) -> usize {
    offset_of!(Cpu, ps) + 16 * number
}

fn field(number: usize) -> usize {
    offset_of!(Cpu, cr) + number
}

impl<'a> Translator<'a> {
    pub fn new(
        console: &'a Console,
        stubs: &'a Stubs,
        known: &'a dyn Fn(u32) -> Option<usize>,
        base: usize,
    ) -> Self {
        Self {
            asm: Asm::default(),
            console,
            stubs,
            known,
            base,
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
        self.asm.set(VALUE, at);
        self.asm.ldr_at(VALUE, RAM, VALUE);
        self.asm.set(0, word.swap_bytes());
        self.asm.cmp(VALUE, 0);
        let right = self.asm.b_if(Cond::Eq);
        self.asm.set(AT, self.start);
        self.jump(self.stubs.stale, false);
        self.asm.fill_here(right);
    }

    pub(super) fn cycles(&self) -> u32 {
        self.count * CYCLES_PER_INSTRUCTION as u32
    }

    // Registers.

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
            self.asm.str(reg, CPU, gpr(old));
        }
        if given.load {
            self.asm.ldr(given.reg, CPU, gpr(number));
        }
        given.reg
    }

    pub(super) fn float(&mut self, number: usize, load: bool, write: bool) -> Reg {
        let given = self.floats.take(number, load, write);
        if let Some((old, reg)) = given.store {
            self.asm.str_q(reg, CPU, ps(old));
        }
        if given.load {
            self.asm.ldr_q(given.reg, CPU, ps(number));
        }
        given.reg
    }

    fn changed(&self) -> Changed {
        (self.integers.changed(), self.floats.changed())
    }

    fn store(&mut self, (integers, floats): &Changed) {
        for &(number, reg) in integers {
            self.asm.str(reg, CPU, gpr(number));
        }
        for &(number, reg) in floats {
            self.asm.str_q(reg, CPU, ps(number));
        }
    }

    fn write_back(&mut self) {
        let changed = self.changed();
        self.store(&changed);
    }

    // Ways out.

    fn jump(&mut self, goal: usize, link: bool) {
        let distance = goal as i64 - (self.base + self.asm.here()) as i64;
        self.asm.b_by(distance, link);
    }

    /// Leaves the block; everything is written back. `Field` goals are looked up.
    fn exit(&mut self, goal: Goal, cycles: u32) {
        self.asm.subs_const(SLICE, SLICE, cycles);
        match goal {
            Goal::Field(place) => {
                self.asm.ldr(AT, CPU, place);
                // The link and count registers keep two bits that no address has.
                self.asm.and_const(AT, AT, !3, ZR);
                self.look_up();
            }
            Goal::Known(goal) => {
                let over = self.asm.b_if(Cond::Le);
                if goal == self.start && self.console.waits(self.start, self.pc) {
                    self.asm.set(AT, goal);
                    self.jump(self.stubs.wait, false);
                    self.asm.fill_here(over);
                } else if let Some(at) = self.goal(goal) {
                    self.jump(at, false);
                    self.asm.fill_here(over);
                } else {
                    self.links.push((goal, self.asm.here()));
                    let unknown = self.asm.b();
                    self.asm.fill_here(unknown);
                    self.asm.fill_here(over);
                }
                self.asm.set(AT, goal);
                self.jump(self.stubs.leave, false);
            }
        }
    }

    /// Ends the block and gives the console a look at things, with or without time left.
    pub(super) fn leave(&mut self) {
        self.asm.subs_const(SLICE, SLICE, self.cycles());
        self.asm.set(AT, self.pc.wrapping_add(4));
        self.jump(self.stubs.leave, false);
    }

    fn goal(&self, pc: u32) -> Option<usize> {
        if pc == self.start {
            Some(self.base)
        } else {
            (self.known)(pc)
        }
    }

    /// Goes on at the address in `AT` if there is time left (flags) and a block.
    fn look_up(&mut self) {
        let over = self.asm.b_if(Cond::Le);
        match self.console.hw.model {
            Model::GameCube => self.asm.ubfx(VALUE, AT, 2, 23),
            Model::Wii => {
                self.asm.ubfx(VALUE, AT, 2, 24);
                self.asm.ubfx(0, AT, 28, 1);
                self.asm.bfi(VALUE, 0, 24, 1);
            }
        }
        self.asm.ldr_words(VALUE, TABLE, VALUE);
        self.asm.add_x(VALUE, CODE, VALUE);
        self.asm.br(VALUE);
        self.asm.fill_here(over);
        self.jump(self.stubs.leave, false);
    }

    /// The number in register 0 as a single without rounding, into `VALUE`.
    pub(super) fn cut_to_single(&mut self) {
        self.jump(self.stubs.cut, true);
    }

    fn call_execute(&mut self, code: u32, pc: u32, cycles: u32) {
        self.asm.set(AT, code);
        self.asm
            .set_x(WHERE, u64::from(pc) | u64::from(cycles) << 32);
        self.jump(self.stubs.execute, true);
    }

    /// Lets the interpreter run an instruction that always goes on after itself.
    pub(super) fn interpret(&mut self, code: u32) {
        self.write_back();
        self.call_execute(code, self.pc, self.cycles());
        self.integers.forget();
        self.floats.forget();
        self.flags = None;
        self.formats_checked = 0;
    }

    /// Lets the interpreter run an instruction that may go elsewhere.
    pub(super) fn interpret_branch(&mut self, code: u32, ends: bool) {
        self.interpret(code);
        let goal = Goal::Field(offset_of!(Cpu, pc));
        if ends {
            return self.exit(goal, self.cycles());
        }
        self.asm.ldr(AT, CPU, offset_of!(Cpu, pc));
        self.asm.set(VALUE, self.pc.wrapping_add(4));
        self.asm.cmp(AT, VALUE);
        let hole = self.asm.b_if(Cond::Ne);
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

    /// The interpreter runs this instruction instead of the code between `holes` and here.
    pub(super) fn resume_if(&mut self, holes: Vec<Hole>, code: u32) {
        self.cold.push(Cold::Resume {
            holes,
            back: self.asm.here(),
            changed: self.changed(),
            all: (self.integers.all(), self.floats.all()),
            code,
            pc: self.pc,
            cycles: self.cycles(),
        });
    }

    fn check_fpu(&mut self, code: u32) {
        self.fpu_checked = true;
        self.asm.ldr(VALUE, CPU, offset_of!(Cpu, msr));
        let bit = msr::FP.trailing_zeros();
        let hole = self.asm.b_bit(VALUE, bit, false);
        self.cold.push(Cold::Last {
            hole,
            changed: self.changed(),
            code,
            pc: self.pc,
            cycles: self.cycles(),
        });
    }

    fn finish_cold(&mut self) {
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
                        self.value_from(holds);
                    }
                    self.asm
                        .set_x(WHERE, u64::from(next) | u64::from(cycles) << 32);
                    if write {
                        self.jump(self.stubs.writes[size], true);
                    } else {
                        self.jump(self.stubs.reads[size], true);
                        self.value_to(holds);
                    }
                    let hole = self.asm.b();
                    self.asm.fill(hole, back);
                }
                Cold::Resume {
                    holes,
                    back,
                    changed,
                    all,
                    code,
                    pc,
                    cycles,
                } => {
                    for hole in holes {
                        self.asm.fill_here(hole);
                    }
                    self.store(&changed);
                    self.call_execute(code, pc, cycles);
                    for (number, reg) in all.0 {
                        self.asm.ldr(reg, CPU, gpr(number));
                    }
                    for (number, reg) in all.1 {
                        self.asm.ldr_q(reg, CPU, ps(number));
                    }
                    let hole = self.asm.b();
                    self.asm.fill(hole, back);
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
            }
        }
    }

    fn value_from(&mut self, holds: Holds) {
        match holds {
            Holds::Value => {}
            Holds::Integer(reg) => self.asm.mov(VALUE, reg),
            Holds::Single(reg) => self.asm.fmov_w_s(VALUE, reg),
            Holds::Double(reg) => self.asm.fmov_x_d(VALUE, reg),
        }
    }

    fn value_to(&mut self, holds: Holds) {
        match holds {
            Holds::Value => {}
            Holds::Integer(reg) => self.asm.mov(reg, VALUE),
            Holds::Single(reg) => self.asm.fmov_s_w(reg, VALUE),
            Holds::Double(reg) => self.asm.fmov_d_x(reg, VALUE),
        }
    }

    // Memory.

    /// The address of a load or store with a displacement goes into `AT`.
    pub(super) fn displaced(&mut self, op: &Op, offset: u32) {
        if op.a() == 0 {
            self.asm.set(AT, offset);
        } else {
            let a = self.read(op.a());
            self.asm.add_const(AT, a, offset, 0);
        }
    }

    pub(super) fn indexed(&mut self, op: &Op) {
        let b = self.read(op.b());
        if op.a() == 0 {
            self.asm.mov(AT, b);
        } else {
            let a = self.read(op.a());
            self.asm.add(AT, a, b);
        }
    }

    /// Checks the address in `AT`: main memory goes on with the place in register 0. All
    /// registers of the instruction must have been asked for before.
    pub(super) fn check(&mut self) -> Hole {
        self.asm.and_const(0, AT, 0x3FFF_FFFF, ZR);
        self.asm.cmp(0, LIMIT);
        self.flags = None;
        self.asm.b_if(Cond::Cs)
    }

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

    // Conditions.

    /// Writes condition field `number` from the flags of a comparison just made.
    pub(super) fn set_field(&mut self, number: usize, kind: Compared) {
        if kind == Compared::Float {
            self.asm.set(VALUE, 1);
            self.asm.csel(VALUE, TWO, VALUE, Cond::Eq);
            self.asm.set(0, 4);
            self.asm.csel(VALUE, 0, VALUE, Cond::Gt);
            self.asm.set(0, 8);
            self.asm.csel(VALUE, 0, VALUE, Cond::Mi);
            self.asm.ldr(0, CPU, offset_of!(Cpu, fpscr));
            self.asm.bfi(0, VALUE, 12, 4);
            self.asm.str(0, CPU, offset_of!(Cpu, fpscr));
        } else {
            let less = if kind == Compared::Signed {
                Cond::Lt
            } else {
                Cond::Lo
            };
            self.asm.cset(VALUE, Cond::Ne);
            self.asm.cinc(VALUE, VALUE, less);
            self.asm.lsl(VALUE, TWO, VALUE);
            self.asm.ldrb(0, CPU, offset_of!(Cpu, so));
            self.asm.orr(VALUE, VALUE, 0);
        }
        self.asm.strb(VALUE, CPU, field(number));
        self.flags = Some((number, kind));
    }

    /// Condition field 0 for a result, if the instruction wants it.
    pub(super) fn record(&mut self, op: &Op, value: Reg) {
        if op.rc() {
            self.asm.cmp_const(value, 0, ZR);
            self.set_field(0, Compared::Signed);
        }
    }

    /// A branch if condition bit `bit` is `wanted`.
    fn b_condition(&mut self, bit: usize, wanted: bool) -> Hole {
        if let Some((number, kind)) = self.flags {
            if number == bit / 4 {
                let cond = match (bit % 4, kind) {
                    (0, Compared::Signed) => Some(Cond::Lt),
                    (0, Compared::Unsigned) => Some(Cond::Lo),
                    (0, Compared::Float) => Some(Cond::Mi),
                    (1, Compared::Unsigned) => Some(Cond::Hi),
                    (1, _) => Some(Cond::Gt),
                    (2, _) => Some(Cond::Eq),
                    (_, Compared::Float) => Some(Cond::Vs),
                    _ => None,
                };
                if let Some(cond) = cond {
                    return self.asm.b_if(if wanted { cond } else { cond.not() });
                }
            }
        }
        self.asm.ldrb(VALUE, CPU, field(bit / 4));
        self.asm.b_bit(VALUE, 3 - bit as u32 % 4, wanted)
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
            let place = offset_of!(Cpu, ctr);
            self.asm.ldr(VALUE, CPU, place);
            self.asm.sub_const(VALUE, VALUE, 1);
            self.asm.str(VALUE, CPU, place);
            let zero = how & 2 != 0;
            if how & 16 != 0 {
                let hole = if zero {
                    self.asm.cbz(VALUE)
                } else {
                    self.asm.cbnz(VALUE)
                };
                return self.exit_if(hole, goal);
            }
            stays = Some(if zero {
                self.asm.cbnz(VALUE)
            } else {
                self.asm.cbz(VALUE)
            });
        }
        let hole = self.b_condition(op.a(), how & 8 != 0);
        self.exit_if(hole, goal);
        if let Some(stays) = stays {
            self.asm.fill_here(stays);
        }
    }

    fn set_link(&mut self) {
        self.asm.set(VALUE, self.pc.wrapping_add(4));
        self.asm.str(VALUE, CPU, offset_of!(Cpu, lr));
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
        let bit = |asm: &mut Asm, to: Reg, bit: usize| {
            asm.ldrb(to, CPU, field(bit / 4));
            asm.ubfx(to, to, 3 - bit as u32 % 4, 1);
        };
        bit(&mut self.asm, VALUE, op.a());
        bit(&mut self.asm, 0, op.b());
        let asm = &mut self.asm;
        match kind {
            33 | 449 => asm.orr(VALUE, VALUE, 0),
            129 => asm.bic(VALUE, VALUE, 0),
            193 | 289 => asm.eor(VALUE, VALUE, 0),
            225 | 257 => asm.and(VALUE, VALUE, 0),
            _ => asm.orn(VALUE, VALUE, 0),
        }
        if matches!(kind, 33 | 225 | 289) {
            asm.eor_const(VALUE, VALUE, 1, ZR);
        }
        let place = field(op.d() / 4);
        asm.ldrb(0, CPU, place);
        asm.bfi(0, VALUE, 3 - op.d() as u32 % 4, 1);
        asm.strb(0, CPU, place);
        if self.flags.is_some_and(|(f, _)| f == op.d() / 4) {
            self.flags = None;
        }
    }
}
