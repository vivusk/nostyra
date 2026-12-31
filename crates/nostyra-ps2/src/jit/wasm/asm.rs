//! Writes the instructions of blocks and of the vector units' programs; see the shared
//! writer. This file has what concerns the console: where its registers are, and the ways
//! between blocks and to the core. The rest is in `vectors` and `numbers`.

use std::mem::offset_of;
use std::ops::{Deref, DerefMut};

use nostyra_jit_kit::wasm::code::{Function, Kind, Local, Writer};
use nostyra_jit_kit::wasm::{self, Near, LOADS, STORES};

use super::bridge::Places;
use super::{stub, FIRST_VECTORS};
use crate::console::Console;
use crate::ee::cpu::Cpu;
use crate::jit::calls;
use crate::jit::translate::names::{unit, Reg};
use crate::jit::translate::names::{AT, CPU, RAM, SLICE, SP, TABLE, UNIT, VALUE, WHERE};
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

const NONE: Local = Local::MAX;

pub struct Asm {
    base: wasm::Asm,
    pub(super) places: Places,
    of_unit: bool,
    vectors: [Local; FIRST_VECTORS],
    quotients_written: bool,
}

impl Deref for Asm {
    type Target = wasm::Asm;

    fn deref(&self) -> &wasm::Asm {
        &self.base
    }
}

impl DerefMut for Asm {
    fn deref_mut(&mut self) -> &mut wasm::Asm {
        &mut self.base
    }
}

impl Asm {
    fn with_bases(places: Places, of_unit: bool, bases: [(Reg, Near); 2]) -> Self {
        let mut bases = bases.to_vec();
        bases.push((SP, Near(None, places.frame)));
        Self {
            base: wasm::Asm::new(places.memory, bases),
            places,
            of_unit,
            vectors: [NONE; FIRST_VECTORS],
            quotients_written: false,
        }
    }

    /// For a block of the main processor.
    pub fn new(places: Places) -> Self {
        let in_console = |part: usize| Near(Some(FIRST), part as u32);
        let bases = [
            (UNIT, in_console(offset_of!(Console, vu0.reg))),
            (CPU, in_console(offset_of!(Console, cpu))),
        ];
        Self::with_bases(places, false, bases)
    }

    /// For a program of a vector unit. The state of the pipelines has the name of the main
    /// processor's registers.
    pub fn of_unit(places: Places) -> Self {
        let bases = [(UNIT, Near(Some(FIRST), 0)), (CPU, Near(Some(SECOND), 0))];
        Self::with_bases(places, true, bases)
    }

    /// The registers that a unit's programs keep, and where they live between blocks.
    /// Whether they change is there, too.
    fn kept(&self) -> Vec<(Local, bool, Near)> {
        let integers = (1..16).map(|i| (unit::integer(i), UNIT, offset_of!(Registers, vi) + i * 4));
        integers
            .chain([
                (unit::STATUS, UNIT, offset_of!(Registers, status)),
                (unit::CLIP, unit::STATE, units::CLIP * 4),
                (unit::CYCLES, unit::STATE, units::CYCLES * 4),
                (unit::BEFORE, unit::STATE, units::BEFORE * 4),
            ])
            .filter_map(|(reg, base, at)| {
                let (local, is_written) = self.used(reg)?;
                Some((local, is_written, self.near(base, at)))
            })
            .collect()
    }

    pub fn into_code(mut self) -> Function {
        let (mut first, mut save) = (Writer::default(), Writer::default());
        if self.of_unit {
            for (local, is_written, Near(base, by)) in self.kept() {
                first.get(base.unwrap_or(FIRST));
                first.access(LOADS[2].0, LOADS[2].1, by);
                first.set(local);
                if is_written {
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
        self.base
            .out
            .finish(&first.into_bytes(), &save.into_bytes())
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

    pub(super) fn quotients_change(&mut self) {
        self.quotients_written = true;
    }

    // ---- memory ----

    pub fn ldr_at(&mut self, t: Reg, n: Reg, m: Reg) {
        if n != TABLE {
            return self.base.ldr_at(t, n, m);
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
        let list = self.places.table;
        self.out.access(0x28, 2, list);
        self.out.op(0x6A);
        self.out.access(LOADS[2].0, LOADS[2].1, 0);
        self.put(t);
    }

    /// Moves of `1 << size` bytes of main memory, `at` from its start.
    pub fn load(&mut self, size: usize, to: Reg, at: Reg) {
        if size == 4 {
            self.ldr_q_at(to, RAM, at);
        } else {
            self.base.load(size, to, at);
        }
    }

    pub fn store(&mut self, size: usize, from: Reg, at: Reg) {
        if size == 4 {
            self.str_q_at(from, RAM, at);
        } else {
            self.base.store(size, from, at);
        }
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
        let room = self.places.quad;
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
            self.out.access_vector(0x0B, 4, room);
        }
        self.out.get(FIRST);
        self.get32(AT);
        match goal {
            stub::EXECUTE => self.out.i64(0),
            _ if quad => self.out.i64(room.into()),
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
            self.out.access_vector(0x00, 4, room);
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
}

const fn pc_at() -> u32 {
    (offset_of!(Console, cpu) + offset_of!(Cpu, pc)) as u32
}

const fn slice_at() -> u32 {
    (offset_of!(Console, cpu) + offset_of!(Cpu, slice)) as u32
}
