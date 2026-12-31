//! Translates a block: the instructions from an address on, up to a jump that is always
//! taken. What jumps away before that is on the way out of it.
//!
//! The clock and the looks at events are exactly those of `run.rs`: `code.rs` says where
//! they are.

use super::names::r;
use super::names::{Cond, Hole, Reg, AT, CPU, SLICE, T, TABLE, VALUE, ZR};
use super::{order, Key, Mode, GO_ON, INTERPRET, LOOK, PART};
use crate::code::PAGE;
use crate::cpu::Cpu;
use crate::decode::decode;
use crate::jit::machine::asm::Asm;
use crate::jit::machine::{Base, Code, Stubs};
use crate::memory::{OPS, RAM};
use crate::op::{cost, has_slot, kind as k, Op};
use crate::run::is_code;
use std::mem::offset_of;

/// Instructions of a block, at most, and those after which it ends with the next branch.
const LONGEST: usize = 128;
const LONG: usize = 48;

/// A block of the program's code, translated.
pub struct Block {
    pub code: Code,
    /// Branches to other blocks, and the place of each.
    pub links: Vec<(Key, usize)>,
    pub source: Source,
}

/// What a block was made from.
#[derive(Default)]
pub struct Source {
    /// The first instruction's number in main memory, and all of them.
    pub at: usize,
    pub code: Vec<u16>,
    /// Numbers that the code has in it: where, and which.
    pub constants: Vec<(u32, u32)>,
    pub is_interpreted: bool,
}

/// Code that is seldom needed, behind the rest of the block.
pub(super) enum Cold {
    /// The interpreter runs the instruction, then the block goes on.
    Rare { holes: Vec<Hole>, order: Order },
    /// An access under another name, or to something else than main memory.
    Access(super::access::Elsewhere),
    /// A result of zero that may be a wrong one: see `floating.rs`.
    Zero {
        hole: Hole,
        kind: u8,
        numbers: [Reg; 2],
        resume: usize,
        order: Order,
    },
    /// Leaves, with the time that the block took until then if that is not counted yet.
    Leave {
        hole: Hole,
        to: Option<u32>,
        spent: u32,
    },
    /// The rest of a jump, in the mode at that place.
    Jump {
        hole: Hole,
        to: u32,
        spent: u32,
        mode: Mode,
        has_lost_mode: bool,
    },
}

/// An instruction for the interpreter.
#[derive(Clone, Copy)]
pub(super) struct Order {
    pc: u32,
    what: u64,
    /// Behind the instruction, in this code.
    pub done: usize,
}

pub struct Translator<'a> {
    pub(super) asm: Asm,
    pub(super) ram: &'a [u8; RAM],
    pub(super) stubs: &'a Stubs,
    way: &'a dyn Fn(Key) -> Option<usize>,
    /// Whether a number in main memory is one that stays.
    stays: &'a dyn Fn(u32) -> bool,
    links: Vec<(Key, usize)>,
    pub(super) cold: Vec<Cold>,
    pub(super) source: Source,
    pub(super) mode: Mode,
    /// FPSCR may be anything after a slot has changed it.
    has_lost_mode: bool,
    /// What the program's registers surely contain.
    pub(super) known: [Option<u32>; 16],
    /// The time of the block up to and with this instruction.
    pub(super) spent: u32,
    /// Address of this instruction, or of the jump whose slot this is.
    pub(super) pc: u32,
    pub(super) in_slot: bool,
}

/// Where a jump goes.
#[derive(Clone, Copy)]
enum Goal {
    Known(u32),
    /// The address is in a register.
    In(Reg),
    /// It is in `cpu.goal`: the slot may have changed the register.
    Kept,
}

impl<'a> Translator<'a> {
    pub fn new(
        ram: &'a [u8; RAM],
        stubs: &'a Stubs,
        way: &'a dyn Fn(Key) -> Option<usize>,
        stays: &'a dyn Fn(u32) -> bool,
        base: Base,
    ) -> Self {
        Self {
            asm: Asm::new(base),
            ram,
            stubs,
            way,
            stays,
            links: Vec::new(),
            cold: Vec::new(),
            source: Source::default(),
            mode: Mode::of(0),
            has_lost_mode: false,
            known: [None; 16],
            spent: 0,
            pc: 0,
            in_slot: false,
        }
    }

    fn opcode(&self, at: usize) -> u16 {
        let place = at % OPS * 2;
        u16::from_le_bytes([self.ram[place], self.ram[place + 1]])
    }

    /// The address of an instruction near here.
    fn address(&self, at: usize) -> u32 {
        self.pc & 0xFF00_0000 | (at as u32 * 2) & (RAM as u32 - 1)
    }

    pub fn block(mut self, key: Key) -> Block {
        (self.pc, self.mode) = (key.pc(), key.mode());
        let mut at = key.pc() as usize % RAM / 2;
        self.source.at = at;
        while self.instruction(&mut at) {}
        for cold in std::mem::take(&mut self.cold) {
            self.cold(cold);
        }
        Block {
            code: self.asm.into_code(),
            links: self.links,
            source: self.source,
        }
    }

    /// A block that asks for the interpreter: its code changes all the time.
    pub fn interpreted(mut self, key: Key) -> Block {
        self.leave(key.pc(), INTERPRET);
        self.source.at = key.pc() as usize % RAM / 2;
        self.source.is_interpreted = true;
        Block {
            code: self.asm.into_code(),
            links: self.links,
            source: self.source,
        }
    }

    /// The instruction at `at`, and its slot; moves on. Whether the block goes on.
    fn instruction(&mut self, at: &mut usize) -> bool {
        let codes = [self.opcode(*at), self.opcode(*at + 1)];
        let op = decode(codes[0], codes[1]);
        self.pc = self.address(*at);
        let before = self.spent;
        self.source.code.push(codes[0]);
        self.spent += cost(op.kind());
        *at += 1;
        let ends_page = at.is_multiple_of(PAGE);
        if has_slot(op.kind()) && op.kind() != k::Rte {
            self.source.code.push(codes[1]);
            self.spent += cost(op.slot().kind());
            return self.jump_with_slot(op, at);
        }
        match op.kind() {
            k::Bt | k::Bf => {
                let to = self.address((*at + 1).wrapping_add_signed(op.distance() as isize));
                self.branch(T, op.kind() == k::Bt, to);
                if ends_page {
                    self.look(*at);
                }
                let is_long = self.source.code.len() >= LONG;
                if is_long {
                    self.go_on(*at);
                }
                return !is_long;
            }
            k::Rte | k::Trapa | k::Sleep | k::LdcSr | k::LdcIncSr | k::Service | k::Illegal => {
                if before != 0 {
                    self.asm.subs_const(SLICE, SLICE, before);
                }
                self.leave(self.pc, INTERPRET);
                return false;
            }
            _ => {}
        }
        *at += self.plain(op, *at);
        if matches!(op.kind(), k::LdsFpscr | k::LdsIncFpscr) {
            self.asm.subs_const(SLICE, SLICE, self.spent);
            self.leave(self.address(*at), if ends_page { LOOK } else { GO_ON });
            return false;
        }
        if ends_page {
            self.look(*at);
        }
        let is_long = self.source.code.len() >= LONGEST;
        if is_long {
            self.go_on(*at);
        }
        !is_long
    }

    /// Two or more instructions are done at once: this many follow.
    fn plain(&mut self, op: Op, at: usize) -> usize {
        if op.kind() == k::Rotcl {
            if let Some((joined, more)) = self.division(op, at) {
                self.execute(joined);
                self.forget([joined.n(), joined.number() as usize & 15]);
                return more;
            }
        }
        self.one(op);
        0
    }

    /// A row of ROTCL and DIV1, as in `code.rs`. Not over the end of a page.
    fn division(&mut self, first: Op, at: usize) -> Option<(Op, usize)> {
        let step = |this: &Self, at: usize| {
            let (turn, step) = (decode(this.opcode(at), 0), decode(this.opcode(at + 1), 0));
            let is_step = turn.kind() == k::Rotcl && step.kind() == k::Div1;
            (is_step && turn.n() == first.n()).then_some((step.n(), step.m()))
        };
        let start = at - 1;
        let (n, m) = step(self, start)?;
        let low = first.n();
        let room = (PAGE - 1 - start % PAGE) / 2;
        if n == m || n == low || m == low || room == 0 {
            return None;
        }
        let same = |count: &usize| step(self, start + 2 * count) == Some((n, m));
        let count = (1..room.min(64)).take_while(same).count() + 1;
        for i in 1..2 * count {
            let code = self.opcode(start + i);
            self.source.code.push(code);
            self.spent += cost(decode(code, 0).kind());
        }
        let what = (low | count << 4) as i32;
        Some((Op::new(k::Divide, n as u32, m as u32, what), 2 * count - 1))
    }

    // ---- jumps ----

    fn jump_with_slot(&mut self, op: Op, at: &mut usize) -> bool {
        let slot = op.slot();
        let behind = *at + 1;
        let near = self.address(behind.wrapping_add_signed(op.distance() as isize));
        let back = self.address(behind);
        let n = op.n();
        if matches!(op.kind(), k::BtS | k::BfS) {
            let mut flag = T;
            if writes_t(slot.kind()) {
                self.asm.str(T, CPU, offset_of!(Cpu, goal));
                flag = VALUE;
            }
            self.slot(slot);
            if flag == VALUE {
                self.asm.ldr(VALUE, CPU, offset_of!(Cpu, goal));
            }
            self.branch(flag, op.kind() == k::BtS, near);
            *at = behind;
            if self.has_lost_mode {
                self.jump(Goal::Known(back));
                return false;
            }
            self.look(behind);
            let is_long = self.source.code.len() >= LONG;
            if is_long {
                self.go_on(behind);
            }
            return !is_long;
        }
        let far = |this: &Self| match this.known[n] {
            Some(address) => Goal::Known(address),
            None => Goal::In(r(n)),
        };
        let mut goal = match op.kind() {
            k::Bra | k::Bsr => Goal::Known(near),
            k::Jmp | k::Jsr => far(self),
            k::Rts => {
                self.asm.ldr(AT, CPU, offset_of!(Cpu, pr));
                Goal::In(AT)
            }
            // BRAF and BSRF: from behind the slot.
            _ => match far(self) {
                Goal::Known(by) => Goal::Known(back.wrapping_add(by)),
                _ => {
                    self.asm.add_const(AT, r(n), back, 0);
                    Goal::In(AT)
                }
            },
        };
        if matches!(op.kind(), k::Bsr | k::Jsr | k::Bsrf) {
            self.asm.set(VALUE, back);
            self.asm.str(VALUE, CPU, offset_of!(Cpu, pr));
        }
        if let (Goal::In(reg), true) = (goal, slot.kind() != k::Nop) {
            self.asm.str(reg, CPU, offset_of!(Cpu, goal));
            goal = Goal::Kept;
        }
        self.slot(slot);
        self.jump(goal);
        false
    }

    fn slot(&mut self, op: Op) {
        self.in_slot = true;
        if op.kind() == k::Illegal {
            self.execute(op);
        } else {
            self.one(op);
        }
        self.has_lost_mode = matches!(op.kind(), k::LdsFpscr | k::LdsIncFpscr);
        self.in_slot = false;
    }

    /// Goes to `to` if `flag` is as wanted.
    fn branch(&mut self, flag: Reg, wanted: bool, to: u32) {
        // Loops go back, everything else is as likely to go on.
        if to > self.pc {
            let hole = if wanted {
                self.asm.cbnz(flag)
            } else {
                self.asm.cbz(flag)
            };
            return self.cold.push(Cold::Jump {
                hole,
                to,
                spent: self.spent,
                mode: self.mode,
                has_lost_mode: self.has_lost_mode,
            });
        }
        let past = if wanted {
            self.asm.cbz(flag)
        } else {
            self.asm.cbnz(flag)
        };
        self.jump(Goal::Known(to));
        self.asm.fill_here(past);
    }

    /// Events are looked at before instruction `at`, and the block goes on.
    fn look(&mut self, at: usize) {
        self.asm.cmp_const(SLICE, self.spent, ZR);
        let hole = self.asm.b_if(Cond::Le);
        self.later(Cold::Leave {
            hole,
            to: Some(self.address(at)),
            spent: self.spent,
        });
    }

    /// Ends the block where nobody looks at events.
    fn go_on(&mut self, at: usize) {
        self.asm.subs_const(SLICE, SLICE, self.spent);
        self.link(self.address(at), GO_ON);
    }

    /// Ends the block with a jump, before which events are looked at.
    fn jump(&mut self, goal: Goal) {
        let to = match goal {
            Goal::Known(to) => Some(to),
            Goal::In(reg) => {
                if reg != AT {
                    self.asm.mov(AT, reg);
                }
                None
            }
            Goal::Kept => {
                self.asm.ldr(AT, CPU, offset_of!(Cpu, goal));
                None
            }
        };
        self.asm.subs_const(SLICE, SLICE, self.spent);
        let is_known = to.is_some_and(|to| is_code(to) && to & 1 == 0);
        if self.has_lost_mode || to.is_some() && !is_known {
            return match to {
                Some(to) => self.leave(to, LOOK),
                None => self.asm.leave(self.stubs, LOOK),
            };
        }
        let hole = self.asm.b_if(Cond::Le);
        self.later(Cold::Leave { hole, to, spent: 0 });
        match to {
            Some(to) => self.link(to, LOOK),
            None => {
                self.asm.find_block();
                self.asm.leave(self.stubs, LOOK);
            }
        }
    }

    /// Goes to a block whose address is known; comes back with `reason` if there is none.
    fn link(&mut self, to: u32, reason: u32) {
        let key = Key::new(to, self.mode);
        let way = (self.way)(key);
        let place = self.asm.jump_later(way);
        self.links.push((key, place));
        self.leave(to, reason);
    }

    fn leave(&mut self, to: u32, reason: u32) {
        self.asm.set(AT, to);
        self.asm.leave(self.stubs, reason);
    }

    /// Keeps cold code for the end of the block.
    pub(super) fn later(&mut self, cold: Cold) {
        self.cold.push(cold);
    }

    fn cold(&mut self, cold: Cold) {
        match cold {
            Cold::Rare { holes, order } => {
                for hole in holes {
                    self.asm.fill_here(hole);
                }
                self.run_order(order);
            }
            Cold::Access(access) => self.elsewhere(access),
            Cold::Zero {
                hole,
                kind,
                numbers,
                resume,
                order,
            } => self.zero(hole, kind, numbers, resume, order),
            Cold::Leave { hole, to, spent } => {
                self.asm.fill_here(hole);
                if spent != 0 {
                    self.asm.subs_const(SLICE, SLICE, spent);
                }
                match to {
                    Some(to) => self.leave(to, LOOK),
                    None => self.asm.leave(self.stubs, LOOK),
                }
            }
            // The block is complete, so nobody else needs these any more.
            Cold::Jump {
                hole,
                to,
                spent,
                mode,
                has_lost_mode,
            } => {
                self.asm.fill_here(hole);
                (self.spent, self.mode) = (spent, mode);
                self.has_lost_mode = has_lost_mode;
                self.jump(Goal::Known(to));
                for cold in std::mem::take(&mut self.cold) {
                    self.cold(cold);
                }
            }
        }
    }

    // ---- for the interpreter ----

    /// What the interpreter has to know to run this instruction.
    pub(super) fn order(&self, op: Op) -> Order {
        Order {
            pc: self.pc,
            what: order(op, self.spent, self.in_slot),
            done: usize::MAX,
        }
    }

    /// Lets the interpreter run an instruction, and goes on behind it.
    pub(super) fn run_order(&mut self, order: Order) {
        self.asm.set(AT, order.pc);
        self.asm.set_x(VALUE, order.what);
        self.asm.execute(self.stubs);
        if order.done != usize::MAX {
            self.asm.jump_back(order.done);
        }
    }

    pub(super) fn execute(&mut self, op: Op) {
        self.run_order(self.order(op));
    }

    // ---- what is known ----

    pub(super) fn forget(&mut self, registers: impl IntoIterator<Item = usize>) {
        for n in registers {
            self.known[n & 15] = None;
        }
    }

    /// A number becomes the value of a register.
    pub(super) fn set(&mut self, n: usize, value: u32) {
        self.asm.set(r(n), value);
        self.known[n] = Some(value);
    }

    /// A word of main memory that is a part of the program, if it stays what it is.
    pub(super) fn constant(&mut self, place: u32) -> Option<u32> {
        let place = place & (RAM as u32 - 4);
        if !(self.stays)(place) {
            return None;
        }
        let bytes = self.ram[place as usize..].first_chunk()?;
        let value = u32::from_le_bytes(*bytes);
        self.source.constants.push((place, value));
        Some(value)
    }

    /// FSCHG: pairs are moved from now on, or no longer.
    pub(super) fn change_pairs(&mut self) {
        let to = self.mode.other_pairs();
        let by = (to.number() as i64 - self.mode.number() as i64) * PART as i64;
        self.mode = to;
        self.asm.move_table(TABLE, by);
    }
}

/// Whether an instruction in a slot may change T.
fn writes_t(kind: u8) -> bool {
    matches!(
        kind,
        k::AddC
            | k::AddV
            | k::SubC
            | k::SubV
            | k::NegC
            | k::CmpEqImm..=k::Div1
            | k::Dt
            | k::Tst
            | k::TstImm
            | k::TstB
            | k::TasB
            | k::Rotl..=k::Rotcr
            | k::Shll..=k::Shar
            | k::ClrT
            | k::SetT
            | k::FcmpEq
            | k::FcmpGt
    )
}
