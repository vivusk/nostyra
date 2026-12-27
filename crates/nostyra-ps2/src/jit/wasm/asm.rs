//! The instructions that the translators ask for: each does what the ARM64 instruction of
//! that name does. Every register they name is a local variable; the page's own compiler
//! finds registers for those. This file has the names, the moves and the jumps; the rest
//! is in `integers`, `vectors` and `numbers`.

use std::mem::offset_of;

use super::bridge::Places;
use super::code::{Function, Kind, Local, Writer};
use super::{stub, FIRST_VECTORS};
use crate::console::Console;
use crate::ee::cpu::Cpu;
use crate::jit::calls;
use crate::jit::translate::names::{unit, Cond, Hole, Reg};
use crate::jit::translate::names::{AT, CODE, CPU, RAM, SLICE, SP, TABLE, UNIT, VALUE, WHERE, ZR};
use crate::jit::translate::vectors::QUOTIENTS;
use crate::jit::translate::Way;
use crate::jit::units;
use crate::vu::Registers;

/// Parameters of every block: the console or a unit's registers; the cycles left or the
/// state of a unit's pipelines.
pub const FIRST: Local = 0;
const SECOND: Local = 1;

const QUAD_READ: usize = stub::READS + 4;
const QUAD_WRITE: usize = stub::WRITES + 4;

/// More than there are names.
const NAMES: usize = 96;
const NONE: Local = Local::MAX;

/// What was compared last.
#[derive(Clone, Copy)]
pub(super) struct Compared {
    pub kind: Kind,
    pub first: Local,
    pub second: Local,
}

pub struct Asm {
    pub(super) out: Writer,
    pub(super) places: Places,
    of_unit: bool,
    integers: [Local; NAMES],
    vectors: [Local; FIRST_VECTORS],
    /// Names that got a value.
    written: u128,
    quotients_written: bool,
    pub(super) compared: Option<Compared>,
    /// Locals for values on their way.
    spare: Vec<(Kind, Local)>,
}

/// Codes of loads and stores, by size, and what a load does to longer registers.
const LOADS: [(u8, u8); 4] = [(0x31, 0), (0x33, 1), (0x35, 2), (0x29, 3)];
const SIGNED_LOADS: [(u8, u8); 4] = [(0x30, 0), (0x32, 1), (0x34, 2), (0x29, 3)];
const STORES: [(u8, u8); 4] = [(0x3C, 0), (0x3D, 1), (0x3E, 2), (0x37, 3)];

/// Where a value is in memory: a local with an address or none, and a constant.
#[derive(Clone, Copy)]
pub(super) struct Near(Option<Local>, u32);

macro_rules! offset {
    ($($load:ident $store:ident $size:literal)*) => {
        $(pub fn $load(&mut self, t: Reg, n: Reg, at: usize) {
            let place = self.near(n, at);
            let by = self.address(place);
            self.out.access(LOADS[$size].0, LOADS[$size].1, by);
            self.put(t);
        }
        pub fn $store(&mut self, t: Reg, n: Reg, at: usize) {
            let place = self.near(n, at);
            let by = self.address(place);
            self.get(t);
            self.out.access(STORES[$size].0, STORES[$size].1, by);
        })*
    };
}
macro_rules! loads {
    ($($name:ident $list:ident $size:literal)*) => {
        $(pub fn $name(&mut self, t: Reg, n: Reg, m: Reg) {
            let by = self.sum(n, m);
            self.out.access($list[$size].0, $list[$size].1, by);
            self.put(t);
        })*
    };
}

impl Asm {
    /// For a block of the main processor.
    pub fn new(places: Places) -> Self {
        Self {
            out: Writer::default(),
            places,
            of_unit: false,
            integers: [NONE; NAMES],
            vectors: [NONE; FIRST_VECTORS],
            written: 0,
            quotients_written: false,
            compared: None,
            spare: Vec::new(),
        }
    }

    /// For a program of a vector unit.
    pub fn of_unit(places: Places) -> Self {
        Self {
            of_unit: true,
            ..Self::new(places)
        }
    }

    /// The registers that a unit's programs keep, and where they live between blocks.
    fn kept(&self) -> Vec<(Reg, Near)> {
        let integers = (1..16).map(|i| (unit::integer(i), UNIT, offset_of!(Registers, vi) + i * 4));
        integers
            .chain([
                (unit::STATUS, UNIT, offset_of!(Registers, status)),
                (unit::CLIP, unit::STATE, units::CLIP * 4),
                (unit::CYCLES, unit::STATE, units::CYCLES * 4),
                (unit::BEFORE, unit::STATE, units::BEFORE * 4),
            ])
            .filter(|(reg, _, _)| self.integers[*reg as usize] != NONE)
            .map(|(reg, base, at)| (reg, self.near(base, at)))
            .collect()
    }

    pub fn into_code(mut self) -> Function {
        let (mut first, mut save) = (Writer::default(), Writer::default());
        if self.of_unit {
            for (reg, Near(base, by)) in self.kept() {
                let local = self.integers[reg as usize];
                first.get(base.unwrap_or(FIRST));
                first.access(LOADS[2].0, LOADS[2].1, by);
                first.set(local);
                if self.written >> reg & 1 != 0 {
                    save.get(base.unwrap_or(FIRST));
                    save.get(local);
                    save.access(STORES[2].0, STORES[2].1, by);
                }
            }
            let quotients = self.vectors[QUOTIENTS as usize];
            if quotients != NONE {
                let (now, next) = (offset_of!(Registers, q) as u32, units::NEXT_Q as u32 * 4);
                first.get(SECOND);
                first.get(FIRST);
                first.access_vector(0x5C, 2, now);
                first.access_vector(0x56, 2, next);
                first.op(1);
                first.set(quotients);
                if self.quotients_written {
                    for (base, by, lane) in [(FIRST, now, 0), (SECOND, next, 1)] {
                        save.get(base);
                        save.get(quotients);
                        save.access_vector(0x5A, 2, by);
                        save.op(lane);
                    }
                }
            }
        } else {
            let slice = self.name(SLICE);
            first.get(SECOND);
            first.op(0xAC);
            first.set(slice);
        }
        self.out.finish(&first.into_bytes(), &save.into_bytes())
    }

    pub fn here(&self) -> usize {
        self.out.here()
    }

    // ---- names ----

    pub(super) fn name(&mut self, reg: Reg) -> Local {
        let local = self.integers[reg as usize];
        if local != NONE {
            return local;
        }
        let local = self.out.local(Kind::I64);
        self.integers[reg as usize] = local;
        local
    }

    pub(super) fn vector_name(&mut self, reg: Reg) -> Local {
        let local = self.vectors[reg as usize];
        if local != NONE {
            return local;
        }
        let local = self.out.local(Kind::V128);
        self.vectors[reg as usize] = local;
        local
    }

    /// A local for values on their way; the same one for the same number.
    pub(super) fn spare(&mut self, kind: Kind, number: usize) -> Local {
        let known = self.spare.iter().filter(|(k, _)| *k == kind).nth(number);
        if let Some((_, local)) = known {
            return *local;
        }
        let local = self.out.local(kind);
        self.spare.push((kind, local));
        self.spare(kind, number)
    }

    /// The value of a register onto the stack, all of it or 32 bits.
    pub(super) fn get(&mut self, reg: Reg) {
        if reg == ZR || reg == CODE {
            return self.out.i64(0);
        }
        let local = self.name(reg);
        self.out.get(local);
    }

    pub(super) fn get32(&mut self, reg: Reg) {
        if reg == ZR {
            return self.out.i32(0);
        }
        self.get(reg);
        self.out.op(0xA7);
    }

    /// From the stack into a register.
    pub(super) fn put(&mut self, reg: Reg) {
        self.written |= 1 << reg;
        let local = self.name(reg);
        self.out.set(local);
    }

    pub(super) fn put32(&mut self, reg: Reg) {
        self.out.op(0xAD);
        self.put(reg);
    }

    pub(super) fn quotients_change(&mut self) {
        self.quotients_written = true;
    }

    // ---- memory ----

    pub(super) fn near(&self, base: Reg, at: usize) -> Near {
        let in_console = |part: usize| Near(Some(FIRST), (part + at) as u32);
        match base {
            SP => Near(None, self.places.frame + at as u32),
            UNIT if self.of_unit => Near(Some(FIRST), at as u32),
            UNIT => in_console(offset_of!(Console, vu0.reg)),
            // The same name for units: the state of their pipelines.
            CPU if self.of_unit => Near(Some(SECOND), at as u32),
            CPU => in_console(offset_of!(Console, cpu)),
            _ => unreachable!("{base} is no address"),
        }
    }

    /// The part of an address that is not constant, onto the stack; gives the rest.
    pub(super) fn address(&mut self, place: Near) -> u32 {
        match place.0 {
            Some(base) => self.out.get(base),
            None => self.out.i32(0),
        }
        place.1
    }

    /// The same for a register in a memory whose place is known.
    pub(super) fn sum(&mut self, base: Reg, index: Reg) -> u32 {
        debug_assert!(base == RAM);
        self.get32(index);
        self.places.memory
    }

    offset! { ldr str 2 ldr_x str_x 3 }
    loads! {
        ldrh_at LOADS 1 ldr_x_at LOADS 3
        ldrsb_at SIGNED_LOADS 0 ldrsh_at SIGNED_LOADS 1 ldrsw_at SIGNED_LOADS 2
    }

    pub fn ldr_at(&mut self, t: Reg, n: Reg, m: Reg) {
        if n != TABLE {
            return self.load(2, t, m);
        }
        // Pages of blocks, by way of a list of them.
        self.get32(m);
        self.out.i32(0xFFC);
        self.out.op(0x71);
        self.get32(m);
        self.out.i32(12);
        self.out.op(0x76);
        self.out.i32(2);
        self.out.op(0x74);
        self.out.access(0x28, 2, self.places.table);
        self.out.op(0x6A);
        self.out.access(LOADS[2].0, LOADS[2].1, 0);
        self.put(t);
    }

    /// Word `m` of a table.
    pub fn ldr_words(&mut self, t: Reg, n: Reg, m: Reg) {
        self.get32(n);
        self.get32(m);
        self.out.i32(2);
        self.out.op(0x74);
        self.out.op(0x6A);
        self.out.access(LOADS[2].0, LOADS[2].1, 0);
        self.put(t);
    }

    pub fn str_at(&mut self, t: Reg, n: Reg, m: Reg) {
        debug_assert!(n == RAM);
        self.store(2, t, m);
    }

    /// Moves of `1 << size` bytes of main memory, `at` from its start.
    pub fn load(&mut self, size: usize, to: Reg, at: Reg) {
        if size == 4 {
            return self.ldr_q_at(to, RAM, at);
        }
        let by = self.sum(RAM, at);
        self.out.access(LOADS[size].0, LOADS[size].1, by);
        self.put(to);
    }

    pub fn store(&mut self, size: usize, from: Reg, at: Reg) {
        if size == 4 {
            return self.str_q_at(from, RAM, at);
        }
        let by = self.sum(RAM, at);
        self.get(from);
        self.out.access(STORES[size].0, STORES[size].1, by);
    }

    // ---- moves ----

    pub fn mov(&mut self, d: Reg, n: Reg) {
        self.get32(n);
        self.put32(d);
    }

    pub fn mov_x(&mut self, d: Reg, n: Reg) {
        if d != n {
            self.get(n);
            self.put(d);
        }
    }

    pub fn set(&mut self, d: Reg, value: u32) {
        self.set_x(d, value.into());
    }

    pub fn set_x(&mut self, d: Reg, value: u64) {
        self.out.i64(value);
        self.put(d);
    }

    fn longer(&mut self, code: u8, d: Reg, n: Reg) {
        self.get(n);
        self.out.op(code);
        self.put(d);
    }

    pub fn sxtb(&mut self, d: Reg, n: Reg) {
        self.longer(0xC2, d, n);
    }

    pub fn sxth(&mut self, d: Reg, n: Reg) {
        self.longer(0xC3, d, n);
    }

    pub fn sxtw(&mut self, d: Reg, n: Reg) {
        self.longer(0xC4, d, n);
    }

    pub fn uxth(&mut self, d: Reg, n: Reg) {
        self.and_const(d, n, 0xFFFF, ZR);
    }

    // ---- jumps ----

    /// Goes to one of the pieces of code that blocks share.
    pub fn jump(&mut self, goal: usize) {
        if self.of_unit {
            self.out.save();
            self.get(AT);
        } else {
            self.keep_place();
            self.out.get(FIRST);
            self.get(SLICE);
            self.out.access(STORES[2].0, STORES[2].1, slice_at());
            let why = if goal == stub::INTERPRET {
                crate::jit::INTERPRET
            } else {
                0
            };
            self.out.i64(why);
        }
        self.out.op(0x0F);
    }

    /// What the block does that does not exist: the way there left its address already.
    pub fn leave_unknown(&mut self) {
        self.out.get(FIRST);
        self.get(SLICE);
        self.out.access(STORES[2].0, STORES[2].1, slice_at());
        self.out.i64(0);
        self.out.op(0x0F);
    }

    /// No branch goes back, see `APART`.
    pub fn jump_back(&mut self, _: usize) {
        unreachable!("branches only go forward");
    }

    /// The address where the program goes on becomes known to the console.
    fn keep_place(&mut self) {
        self.out.get(FIRST);
        self.get(AT);
        self.out.access(STORES[2].0, STORES[2].1, pc_at());
    }

    /// Everything that the next block wants, onto the stack.
    fn hand_over(&mut self) {
        self.out.get(FIRST);
        if self.of_unit {
            self.out.save();
            self.out.get(SECOND);
        } else {
            self.get32(SLICE);
        }
    }

    /// Goes to a block: one of the same module, or the one whose number is at `slot`; if
    /// that is 0, it goes on behind this. Nothing here has to change later.
    pub fn jump_later(&mut self, way: Way) -> usize {
        if let Some(function) = way.known {
            self.hand_over();
            self.out.go(function as u32);
            return 0;
        }
        let number = self.spare(Kind::I32, 0);
        let start = self.here();
        self.out.i32(0);
        self.out.access(0x28, 2, way.slot as u32);
        self.out.tee(number);
        self.out.op(0x45);
        let none = self.out.branch_if(start);
        self.hand_over();
        self.out.get(number);
        self.out.go_indirect();
        self.out.land(none);
        0
    }

    /// Goes to the block with the number in `n`; for the main processor, the one at `AT`.
    pub fn br(&mut self, n: Reg) {
        if !self.of_unit {
            self.keep_place();
        }
        self.hand_over();
        self.get32(n);
        self.out.go_indirect();
    }

    /// Calls a function of the core.
    pub fn call(&mut self, goal: usize) {
        let function = super::function(&calls::calls(), goal) as u32;
        let quad = matches!(goal, QUAD_READ | QUAD_WRITE);
        if self.of_unit {
            self.out.get(SECOND);
            self.out.access(0x28, 2, units::CALL as u32 * 4);
            self.get32(AT);
            self.out.i64(0);
            self.out.i32(function);
            self.out.call_core();
            return self.put(VALUE);
        }
        self.tell_place();
        if quad {
            self.out.i32(0);
            let value = self.vector_name(0);
            self.out.get(value);
            self.out.access_vector(0x0B, 4, self.places.quad);
        }
        self.out.get(FIRST);
        self.get32(AT);
        match goal {
            stub::EXECUTE => self.out.i64(0),
            _ if quad => self.out.i64(self.places.quad.into()),
            _ if goal >= stub::WRITES => self.get(VALUE),
            _ => self.out.i64(0),
        }
        self.out.i32(function);
        self.out.call_core();
        if quad || goal == stub::EXECUTE {
            self.out.op(0x1A);
        } else {
            self.put(VALUE);
        }
        if quad {
            self.out.i32(0);
            self.out.access_vector(0x00, 4, self.places.quad);
            let value = self.vector_name(0);
            self.out.set(value);
        }
        // The slice may have been cut meanwhile.
        self.out.get(FIRST);
        self.out.access(LOADS[2].0, LOADS[2].1, slice_at());
        self.spent();
        self.out.op(0x7C);
        self.put(SLICE);
    }

    /// The block's cycles so far.
    fn spent(&mut self) {
        self.get(WHERE);
        self.out.i64(32);
        self.out.op(0x88);
    }

    /// Tells the console where the block is.
    fn tell_place(&mut self) {
        self.out.get(FIRST);
        self.get(WHERE);
        self.out.access(STORES[2].0, STORES[2].1, pc_at());
        self.out.get(FIRST);
        self.get(SLICE);
        self.spent();
        self.out.op(0x7D);
        self.out.access(STORES[2].0, STORES[2].1, slice_at());
    }

    pub fn b(&mut self) -> Hole {
        Hole(self.out.branch())
    }

    pub fn b_if(&mut self, cond: Cond) -> Hole {
        let start = self.here();
        self.condition(cond);
        Hole(self.out.branch_if(start))
    }

    pub fn cbz(&mut self, n: Reg) -> Hole {
        let start = self.here();
        self.get32(n);
        self.out.op(0x45);
        Hole(self.out.branch_if(start))
    }

    pub fn cbnz(&mut self, n: Reg) -> Hole {
        let start = self.here();
        self.get32(n);
        Hole(self.out.branch_if(start))
    }

    pub fn fill_here(&mut self, hole: Hole) {
        self.out.land(hole.0);
    }
}

const fn pc_at() -> u32 {
    (offset_of!(Console, cpu) + offset_of!(Cpu, pc)) as u32
}

const fn slice_at() -> u32 {
    (offset_of!(Console, cpu) + offset_of!(Cpu, slice)) as u32
}
