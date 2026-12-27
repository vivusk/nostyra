//! Translates one block of the main processor's code.

use super::integers::{Integers, FCR31};
use super::names::{Cond, Hole, Reg, ZR};
use super::names::{AT, CODE, CPU, RAM, SLICE, TABLE, TAKEN, VALUE, WHERE};
use super::vectors::V0;
use super::{Way, OUTSIDE};
use crate::bus::{RAM_BYTES, SCRATCH_BYTES};
use crate::console::Console;
use crate::ee::op::{branches, cycles, ends_block, stands_alone, Op, LONGEST};
use crate::jit::machine::asm::Asm;
use crate::jit::machine::{Base, Code, Stubs, APART};

/// A block of the console's code, translated.
pub struct Block {
    pub code: Code,
    /// Branches to other blocks: the block's address, and the place of the branch.
    #[cfg_attr(target_arch = "wasm32", expect(dead_code))]
    pub links: Vec<(u32, usize)>,
    /// The instructions it was made from.
    pub source: Vec<u32>,
}

/// What an access moves.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// Into or out of a register for integers; whether a load extends the sign.
    Integer {
        signed: bool,
    },
    /// The lowest word of a vector register.
    Single,
    Quad,
}

/// An access that did not go to main memory by its usual name.
struct Cold {
    hole: Hole,
    back: usize,
    size: usize,
    write: bool,
    moved: Moved,
    reg: Reg,
    place: u64,
}

pub struct Translator<'a> {
    pub asm: Asm,
    pub regs: Integers,
    pub console: &'a Console,
    pub stubs: &'a Stubs,
    way: &'a dyn Fn(u32) -> Way,
    links: Vec<(u32, usize)>,
    cold: Vec<Cold>,
    /// Ways out with nothing left of the slice, and the address where to go on.
    tired: Vec<(Hole, u32)>,
    /// Cycles of the block up to and with this instruction.
    spent: u32,
    /// Address of this instruction.
    pub pc: u32,
    /// What `sa` surely is.
    pub shift: Option<u32>,
    pub flags: super::flags::Flags,
}

impl<'a> Translator<'a> {
    pub fn new(
        console: &'a Console,
        stubs: &'a Stubs,
        way: &'a dyn Fn(u32) -> Way,
        base: Base,
    ) -> Self {
        Self {
            asm: Asm::new(base),
            regs: Integers::new(),
            console,
            stubs,
            way,
            links: Vec::new(),
            cold: Vec::new(),
            tired: Vec::new(),
            spent: 0,
            pc: 0,
            shift: None,
            flags: Default::default(),
        }
    }

    /// The block at `start`, an address in main memory by its usual name.
    pub fn block(mut self, start: u32) -> Block {
        let code_at = |pc: u32| self.console.code_at(pc);
        let mut codes = Vec::new();
        for i in 0..LONGEST {
            let pc = start + i * 4;
            let code = code_at(pc);
            if branches(code) {
                let slot = code_at(pc + 4);
                if stands_alone(code, slot) {
                    break;
                }
                codes.extend([code, slot]);
                break;
            }
            codes.push(code);
            if ends_block(code) {
                break;
            }
        }
        // Loops that wait are better off with `shorten`.
        if codes.is_empty() || self.console.only_waits(start) {
            self.asm.set(AT, start);
            self.asm.jump(self.stubs.interpret);
            if codes.is_empty() {
                codes.push(code_at(start));
            }
        } else {
            self.instructions(start, &codes);
        }
        self.finish();
        Block {
            code: self.asm.into_code(),
            links: self.links,
            source: codes,
        }
    }

    fn instructions(&mut self, start: u32, codes: &[u32]) {
        for (i, &code) in codes.iter().enumerate() {
            self.pc = start + i as u32 * 4;
            self.spent += cycles(code);
            if branches(code) {
                let slot = codes[i + 1];
                self.spent += cycles(slot);
                self.branch(code, slot);
                return;
            }
            self.instruction(code);
            if ends_block(code) {
                // The interpreter left the place to go on.
                self.asm
                    .ldr(AT, CPU, std::mem::offset_of!(crate::ee::cpu::Cpu, pc));
                self.leave_by_register();
                return;
            }
        }
        self.save();
        self.leave_to(self.pc + 4);
    }

    fn instruction(&mut self, code: u32) {
        self.regs.unpin();
        if !self.translate(Op(code)) {
            self.interpret(code);
        }
    }

    /// Hands an instruction to the interpreter.
    fn interpret(&mut self, code: u32) {
        self.save();
        self.regs.forget();
        self.shift = None;
        self.set_where(self.pc + 4);
        self.asm.set(AT, code);
        self.asm.call(self.stubs.execute);
    }

    /// Everything that memory does not know yet goes there.
    fn save(&mut self) {
        self.end_flags();
        self.regs.save_all(&mut self.asm);
    }

    fn place(&self, pc: u32) -> u64 {
        u64::from(self.spent) << 32 | u64::from(pc)
    }

    fn set_where(&mut self, pc: u32) {
        let place = self.place(pc);
        self.asm.set_x(WHERE, place);
    }

    // ---- the end of a block ----

    /// Goes to the block at a known address.
    fn leave_to(&mut self, goal: u32) {
        let spent = self.spent;
        self.asm.subs_const(SLICE, SLICE, spent);
        let hole = self.asm.b_if(Cond::Le);
        self.tired.push((hole, goal));
        if goal & (OUTSIDE | 3) != 0 {
            self.asm.set(AT, goal);
            return self.asm.jump(self.stubs.leave);
        }
        // Until the block exists, this goes to the next instruction.
        let place = self.asm.jump_later((self.way)(goal));
        self.links.push((goal, place));
        self.asm.set(AT, goal);
        self.asm.jump(self.stubs.leave);
    }

    /// Goes to the address in `AT`.
    fn leave_by_register(&mut self) {
        let spent = self.spent;
        self.asm.subs_const(SLICE, SLICE, spent);
        let tired = self.asm.b_if(Cond::Le);
        self.asm.test_run(AT, OUTSIDE | 3);
        let away = self.asm.b_if(Cond::Ne);
        self.asm.ldr_at(VALUE, TABLE, AT);
        self.asm.add_x(VALUE, VALUE, CODE);
        self.asm.br(VALUE);
        self.asm.fill_here(tired);
        self.asm.fill_here(away);
        self.asm.jump(self.stubs.leave);
    }

    fn finish(&mut self) {
        for (hole, goal) in std::mem::take(&mut self.tired) {
            self.asm.fill_here(hole);
            self.asm.set(AT, goal);
            self.asm.jump(self.stubs.leave);
        }
        for cold in std::mem::take(&mut self.cold) {
            self.asm.fill_here(cold.hole);
            self.asm.set_x(WHERE, cold.place);
            self.elsewhere(cold.size, cold.write, cold.moved, cold.reg);
            self.asm.jump_back(cold.back);
        }
    }

    fn branch(&mut self, code: u32, slot: u32) {
        self.regs.unpin();
        let op = Op(code);
        let pc = self.pc;
        let after = pc.wrapping_add(8);
        let link = after as i32 as i64 as u64;
        let (rs, rt, rd) = (op.rs() as u8, op.rt() as u8, op.rd() as u8);
        match op.kind() {
            0 => {
                let s = self.regs.read32(&mut self.asm, rs);
                self.asm.mov(TAKEN, s);
                if op.function() == 9 {
                    self.regs.set_constant(&mut self.asm, rd, link);
                }
                self.slot(slot);
                self.save();
                self.asm.mov(AT, TAKEN);
                return self.leave_by_register();
            }
            2 | 3 => {
                if op.kind() == 3 {
                    self.regs.set_constant(&mut self.asm, 31, link);
                }
                self.slot(slot);
                self.save();
                return self.leave_to(op.far(pc));
            }
            _ => {}
        }
        let near = op.near(pc);
        let likely = matches!(op.kind(), 20..=23) || matches!(op.kind(), 1 | 17) && rt & 2 != 0;
        let links = op.kind() == 1 && rt & 16 != 0;
        if likely {
            // The delay slot belongs to the way where the branch is taken.
            let cond = self.condition(op);
            if links {
                self.regs.set_constant(&mut self.asm, 31, link);
            }
            let taken = self.asm.b_if(cond);
            let known = (self.regs.clone(), self.shift, self.flags.clone());
            self.spent -= cycles(slot);
            self.save();
            self.leave_to(after);
            self.spent += cycles(slot);
            (self.regs, self.shift, self.flags) = known;
            self.asm.fill_here(taken);
            self.slot(slot);
            self.save();
            return self.leave_to(near);
        }
        // `b` is a comparison of a register with itself.
        if op.kind() == 4 && rs == rt {
            self.slot(slot);
            self.save();
            return self.leave_to(near);
        }
        let cond = if links || disturbs(slot, op) {
            let cond = self.condition(op);
            self.asm.cset(TAKEN, cond);
            if links {
                self.regs.set_constant(&mut self.asm, 31, link);
            }
            self.slot(slot);
            self.save();
            self.asm.cmp_const(TAKEN, 0, ZR);
            Cond::Ne
        } else {
            self.slot(slot);
            // This way the registers are still there for the comparison.
            self.save();
            self.regs.unpin();
            self.condition(op)
        };
        let taken = self.asm.b_if(cond);
        self.leave_to(after);
        self.asm.fill_here(taken);
        self.leave_to(near);
    }

    fn slot(&mut self, code: u32) {
        self.pc += 4;
        self.instruction(code);
    }

    /// Compares; gives the condition under which the branch is taken.
    fn condition(&mut self, op: Op) -> Cond {
        let (rs, rt) = (op.rs() as u8, op.rt() as u8);
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        match op.kind() {
            1 => {
                let s = regs.read(asm, rs);
                asm.cmp_x_zero(s);
                if rt & 1 == 0 {
                    Cond::Lt
                } else {
                    Cond::Ge
                }
            }
            17 => {
                let fcr = regs.read32(asm, FCR31);
                asm.test_run(fcr, crate::ee::cpu::fcr31::CONDITION);
                if rt & 1 != 0 {
                    Cond::Ne
                } else {
                    Cond::Eq
                }
            }
            kind => {
                match kind & 3 {
                    0 | 1 => self.compare(rs, rt),
                    _ => {
                        let s = regs.read(asm, rs);
                        asm.cmp_x_zero(s);
                    }
                }
                match kind & 3 {
                    0 => Cond::Eq,
                    1 => Cond::Ne,
                    2 => Cond::Le,
                    _ => Cond::Gt,
                }
            }
        }
    }

    /// Compares two registers, on 32 bits where that is the same.
    pub fn compare(&mut self, a: u8, b: u8) {
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        let short = regs.signed(a) && regs.signed(b);
        if let Some(value) = regs.constant(b) {
            if short && value < 4096 {
                let a = regs.read32(asm, a);
                if a != ZR {
                    return asm.cmp_const(a, value as u32, ZR);
                }
            }
        }
        if short {
            let (a, b) = (regs.read32(asm, a), regs.read32(asm, b));
            asm.cmp(a, b);
        } else {
            let (a, b) = (regs.read(asm, a), regs.read(asm, b));
            asm.cmp_x(a, b);
        }
    }

    // ---- memory ----

    /// Moves between memory at register `base` plus `offset` and the register that `reg`
    /// gives once the address is in `AT`. `size` is a power of two.
    pub fn access(
        &mut self,
        op: Op,
        size: usize,
        write: bool,
        moved: Moved,
        reg: impl FnOnce(&mut Self) -> Reg,
    ) {
        let (base, offset) = (op.rs() as u8, op.simm());
        let scratch = |at: u32| RAM_BYTES as u32 + (at & (SCRATCH_BYTES as u32 - 1));
        let even = if size == 4 { !15 } else { !0 };
        if let Some(value) = self.regs.constant(base) {
            let at = (value as u32).wrapping_add(offset) & even;
            let reg = reg(self);
            if at & OUTSIDE == 0 {
                return self.direct_known(at, size, write, moved, reg);
            }
            if at >> 28 == 7 {
                return self.direct_known(scratch(at), size, write, moved, reg);
            }
            self.asm.set(AT, at);
            self.set_where(self.pc);
            return self.elsewhere(size, write, moved, reg);
        }
        let from = self.regs.read32(&mut self.asm, base);
        self.asm.add_const(AT, from, offset, VALUE);
        let reg = reg(self);
        // Where it goes the first time is where it goes nearly every time.
        let first = self.console.cpu.r32(usize::from(base)).wrapping_add(offset);
        let place = self.place(self.pc);
        if first & OUTSIDE != 0 && first >> 28 != 7 {
            self.asm.set_x(WHERE, place);
            return self.elsewhere(size, write, moved, reg);
        }
        let (hole, at) = if first >> 28 == 7 {
            self.asm.lsr_const(VALUE, AT, 28);
            self.asm.cmp_const(VALUE, 7, ZR);
            let hole = self.asm.b_if(Cond::Ne);
            let mask = (SCRATCH_BYTES as u32 - 1) & even;
            self.asm.and_const(VALUE, AT, mask, ZR);
            self.asm.orr_run(VALUE, VALUE, RAM_BYTES as u32);
            (hole, VALUE)
        } else {
            self.asm.test_run(AT, OUTSIDE | !even);
            (self.asm.b_if(Cond::Ne), AT)
        };
        self.direct(at, size, write, moved, reg);
        if !APART {
            let done = self.asm.b();
            self.asm.fill_here(hole);
            self.asm.set_x(WHERE, place);
            self.elsewhere(size, write, moved, reg);
            return self.asm.fill_here(done);
        }
        self.cold.push(Cold {
            hole,
            back: self.asm.here(),
            size,
            write,
            moved,
            reg,
            place,
        });
    }

    fn direct_known(&mut self, at: u32, size: usize, write: bool, moved: Moved, reg: Reg) {
        self.asm.set(AT, at);
        self.direct(AT, size, write, moved, reg);
    }

    /// An access in memory, `at` from its start.
    fn direct(&mut self, at: Reg, size: usize, write: bool, moved: Moved, reg: Reg) {
        let asm = &mut self.asm;
        match (moved, write) {
            (Moved::Integer { signed: true }, false) => match size {
                0 => asm.ldrsb_at(reg, RAM, at),
                1 => asm.ldrsh_at(reg, RAM, at),
                2 => asm.ldrsw_at(reg, RAM, at),
                _ => asm.ldr_x_at(reg, RAM, at),
            },
            (Moved::Single, false) => asm.ldr_s_at(reg, RAM, at),
            (Moved::Single, true) => asm.str_s_at(reg, RAM, at),
            (_, false) => asm.load(size, reg, at),
            (_, true) => asm.store(size, reg, at),
        }
    }

    /// An access to anywhere by way of the shared code; `AT` and `WHERE` are set.
    fn elsewhere(&mut self, size: usize, write: bool, moved: Moved, reg: Reg) {
        if write {
            match moved {
                Moved::Integer { .. } => self.asm.mov_x(VALUE, reg),
                Moved::Single => self.asm.fmov_w_s(VALUE, reg),
                Moved::Quad => self.asm.mov_q(V0, reg),
            }
            return self.asm.call(self.stubs.writes[size]);
        }
        self.asm.call(self.stubs.reads[size]);
        let asm = &mut self.asm;
        match moved {
            Moved::Integer { signed: true } if size < 3 => match size {
                0 => asm.sxtb(reg, VALUE),
                1 => asm.sxth(reg, VALUE),
                _ => asm.sxtw(reg, VALUE),
            },
            Moved::Integer { .. } => asm.mov_x(reg, VALUE),
            Moved::Single => asm.fmov_s_w(reg, VALUE),
            Moved::Quad => asm.mov_q(reg, V0),
        }
    }
}

/// Whether the instruction in the delay slot may change what the branch looks at.
fn disturbs(slot: u32, branch: Op) -> bool {
    let op = Op(slot);
    // Every instruction writes at most to the registers in these two fields.
    let written = 1u32 << op.rt() | 1 << op.rd();
    let read = 1u32 << branch.rs() | 1 << branch.rt();
    match branch.kind() {
        17 => op.kind() == 17,
        1 => written & 1 << branch.rs() & !1 != 0,
        _ => written & read & !1 != 0,
    }
}
