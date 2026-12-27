//! Loads and stores of integers, and the way to memory.

use std::mem::offset_of;

use super::asm::{op, simd, Access, Hint, Kind, CPU};
use super::sites;
use super::translate::Translator;
use crate::blocks::NEAR;
use crate::bus::CACHE_BYTES;
use crate::cpu::Cpu;
use crate::interp::Op;
use crate::model::{Model, MORE_AT, MORE_BYTES, RAM_BYTES};

const CACHE: u32 = 0xE000_0000;
/// The gather pipe, where the console's operating system has it.
const PIPE: u32 = 0xCC00_8000;

/// Room for a whole `lmw` or `dcbz` behind an address that is surely in memory.
const ROOM: u32 = 256;
const FIRST_LIMIT: u32 = RAM_BYTES as u32 - ROOM;

impl Translator<'_> {
    /// The address of a load or store with a displacement goes into the variable `at`.
    pub(super) fn displaced(&mut self, op: &Op, offset: u32) {
        if op.a() == 0 {
            self.asm.i32(offset);
        } else {
            self.read(op.a());
            if offset != 0 {
                self.asm.with(offset, op::I32_ADD);
            }
        }
        self.asm.set(self.spare.at);
    }

    pub(super) fn indexed(&mut self, op: &Op) {
        self.read(op.b());
        if op.a() != 0 {
            self.read(op.a());
            self.asm.op(op::I32_ADD);
        }
        self.asm.set(self.spare.at);
    }

    /// Finds the variable `place` in main memory for `at`, and puts on the stack how it
    /// compares with the limit.
    pub(super) fn check(&mut self, how: u8) {
        self.asm.get(self.spare.at);
        self.asm.with(0x3FFF_FFFF, op::I32_AND);
        self.asm.tee(self.spare.place);
        if self.console.hw.model == Model::GameCube {
            return self.asm.with(FIRST_LIMIT, how);
        }
        // The second memory lies right behind the first; what is in neither goes behind both.
        let place = self.spare.place;
        self.asm.with(FIRST_LIMIT, op::I32_GE_U);
        self.asm.if_(Hint::Seldom, None);
        self.asm.get(place);
        self.asm.with(MORE_AT - RAM_BYTES as u32, op::I32_SUB);
        self.asm.i32(u32::MAX);
        self.asm.get(place);
        self.asm.with(MORE_AT, op::I32_GE_U);
        self.asm.op(op::SELECT);
        self.asm.set(place);
        self.asm.end();
        self.asm.get(place);
        self.asm.with((RAM_BYTES + MORE_BYTES) as u32 - ROOM, how);
    }

    /// Finds the variable `place` for a load or store of `1 << size` bytes at `at`, and
    /// puts on the stack whether `place` is good, or whether it is not. What is in the
    /// console's memory counts from `base`.
    pub(super) fn find(&mut self, size: usize, write: bool, good: bool) {
        let site = self.console.sites.before(self.pc.wrapping_add(4));
        self.gathers = write && site & sites::PIPE != 0;
        if !self.gathers && site & sites::CACHE == 0 {
            self.base = self.places.ram;
            return self.check(if good { op::I32_LT_U } else { op::I32_GE_U });
        }
        self.base = 0;
        let (at, place, word, other) = {
            let spare = &self.spare;
            (spare.at, spare.place, spare.word, spare.other)
        };
        // `other`: it is there. `word`: its place there.
        if self.gathers {
            // The bytes that fill the pipe go the slow way.
            self.load_field(Access::I32Load, offset_of!(Cpu, pipe_bytes));
            self.asm.tee(word);
            self.asm.with(32 - (1 << size), op::I32_LT_U);
            self.asm.get(at);
            self.asm.with(PIPE, op::I32_EQ);
            self.asm.op(op::I32_AND);
        } else {
            self.asm.get(at);
            self.asm.with(CACHE, op::I32_SUB);
            self.asm.tee(word);
            self.asm.with(CACHE_BYTES as u32 - 7, op::I32_LT_U);
        }
        self.asm.set(other);
        self.check(op::I32_LT_U);
        self.asm.get(other);
        self.asm.op(op::I32_OR);
        if !good {
            self.asm.op(op::I32_EQZ);
        }
        self.asm.get(word);
        if self.gathers {
            self.asm.get(CPU);
            self.asm.op(op::I32_ADD);
            self.asm.with(offset_of!(Cpu, pipe) as u32, op::I32_ADD);
        } else {
            self.asm.with(self.places.cache, op::I32_ADD);
        }
        self.asm.get(place);
        self.asm.with(self.places.ram, op::I32_ADD);
        self.asm.get(other);
        self.asm.op(op::SELECT);
        self.asm.set(place);
        if self.gathers {
            self.asm.get(other);
            self.asm.with(size as u32, op::I32_SHL);
            self.asm.set(self.spare.gathered);
        }
    }

    /// After a store to the place that `find` gave.
    pub(super) fn stored(&mut self) {
        if self.gathers {
            let bytes = offset_of!(Cpu, pipe_bytes);
            self.store_field(Access::I32Store, bytes, |t| {
                t.load_field(Access::I32Load, bytes);
                t.asm.get(t.spare.gathered);
                t.asm.op(op::I32_ADD);
            });
        }
    }

    /// Turns the 32 bits on the stack around.
    pub(super) fn turn_word(&mut self) {
        const OUTER: u32 = 0x00FF_00FF;
        let other = self.spare.other;
        self.asm.tee(other);
        self.asm.with(8, op::I32_ROTL);
        self.asm.with(OUTER, op::I32_AND);
        self.asm.get(other);
        self.asm.with(OUTER, op::I32_AND);
        self.asm.with(8, op::I32_ROTR);
        self.asm.op(op::I32_OR);
    }

    /// Turns the lower 16 bits around. What is above them means nothing afterwards.
    fn turn_half(&mut self) {
        let other = self.spare.other;
        self.asm.tee(other);
        self.asm.with(8, op::I32_SHL);
        self.asm.get(other);
        self.asm.with(8, op::I32_SHR_U);
        self.asm.with(0xFF, op::I32_AND);
        self.asm.op(op::I32_OR);
    }

    /// Calls the core to read or write at `at`. Values are as in a register.
    pub(super) fn read_slowly(&mut self, size: usize) {
        self.tell(self.pc.wrapping_add(4));
        self.asm.get(CPU);
        self.asm.get(self.spare.at);
        self.asm.i64(0);
        self.asm.call(self.places.calls.reads[size]);
        self.look_at_slice();
    }

    pub(super) fn write_slowly(&mut self, size: usize, value: impl FnOnce(&mut Self)) {
        self.tell(self.pc.wrapping_add(4));
        self.asm.get(CPU);
        self.asm.get(self.spare.at);
        value(self);
        self.asm.call(self.places.calls.writes[size]);
        self.asm.op(op::DROP);
        self.look_at_slice();
    }

    /// The base register of a load or store with update gets the address.
    pub(super) fn update(&mut self, op: &Op, update: bool) {
        if update {
            self.asm.get(self.spare.at);
            self.write(op.a());
        }
    }

    /// `kind` is the primary opcode without its update bit.
    pub(super) fn access(&mut self, op: &Op, kind: u32, update: bool, indexed: bool) {
        if indexed {
            self.indexed(op);
        } else {
            self.displaced(op, op.simm());
        }
        let place = self.spare.place;
        let size = match kind {
            32 | 36 => 2,
            34 | 38 => 0,
            _ => 1,
        };
        if matches!(kind, 36 | 38 | 44) {
            let s = self.hold(op.d());
            self.find(size, true, true);
            let ram = self.base;
            self.asm.if_(Hint::Often, None);
            self.asm.get(place);
            self.asm.get(s);
            match size {
                0 => self.asm.access(Access::I32Store8, ram, false),
                1 => {
                    self.turn_half();
                    self.asm.access(Access::I32Store16, ram, false);
                }
                _ => {
                    self.turn_word();
                    self.asm.access(Access::I32Store, ram, false);
                }
            }
            self.stored();
            self.asm.else_();
            self.write_slowly(size, |t| {
                t.asm.get(s);
                t.asm.op(op::I64_EXTEND_U);
            });
            self.asm.end();
        } else {
            self.find(size, false, true);
            let ram = self.base;
            self.asm.if_(Hint::Often, Some(Kind::I32));
            self.asm.get(place);
            match size {
                0 => self.asm.access(Access::I32Load8, ram, false),
                1 => {
                    self.asm.access(Access::I32Load16, ram, false);
                    self.turn_half();
                }
                _ => {
                    self.asm.access(Access::I32Load, ram, false);
                    self.turn_word();
                }
            }
            self.asm.else_();
            self.read_slowly(size);
            self.asm.op(op::I32_WRAP);
            self.asm.end();
            match kind {
                40 => self.asm.with(0xFFFF, op::I32_AND),
                42 => self.asm.op(op::I32_EXTEND16),
                _ => {}
            }
            self.write(op.d());
        }
        self.update(op, update);
    }

    /// `lmw` and `stmw`.
    pub(super) fn multiple(&mut self, op: &Op, load: bool) {
        self.displaced(op, op.simm());
        let all: Vec<usize> = (op.d()..32).collect();
        let mut gives = Vec::new();
        if op.a() != 0 {
            gives.push(op.a());
        }
        if !load {
            for &number in &all {
                self.hold(number);
            }
            gives.extend(&all);
        }
        let (ram, place) = (self.places.ram, self.spare.place);
        self.check(op::I32_GE_U);
        self.asm.if_(Hint::Seldom, None);
        self.lend(op.0, &gives, if load { &all } else { &[] });
        self.asm.else_();
        for (i, number) in all.into_iter().enumerate() {
            let at = ram + 4 * i as u32;
            self.asm.get(place);
            if load {
                self.asm.access(Access::I32Load, at, false);
                self.turn_word();
                self.write(number);
            } else {
                self.read(number);
                self.turn_word();
                self.asm.access(Access::I32Store, at, false);
            }
        }
        self.asm.end();
    }

    /// `dcbz`. The interpreter does it for lines so near that this code may be in them.
    pub(super) fn clear_line(&mut self, op: &Op) {
        self.indexed(op);
        let (at, place, ram) = (self.spare.at, self.spare.place, self.places.ram);
        self.asm.get(at);
        self.asm.with(!31, op::I32_AND);
        self.asm.set(at);
        self.check(op::I32_GE_U);
        self.asm.get(at);
        self.asm.with(NEAR, op::I32_AND);
        self.asm.with(self.pc & NEAR, op::I32_EQ);
        self.asm.op(op::I32_OR);
        self.asm.if_(Hint::Seldom, None);
        let gives = if op.a() == 0 {
            vec![op.b()]
        } else {
            vec![op.a(), op.b()]
        };
        self.lend(op.0, &gives, &[]);
        self.asm.else_();
        for half in [0, 16] {
            self.asm.get(place);
            self.asm.v128([0.0; 2]);
            self.asm.access(Access::V128Store, ram + half, false);
        }
        self.asm.end();
    }

    /// Turns the bytes of each number in the vector on the stack around. Uses the
    /// variable `pair`.
    pub(super) fn turn_lanes(&mut self, bytes: u8) {
        self.asm.tee(self.spare.pair);
        self.asm.get(self.spare.pair);
        self.asm
            .shuffle(std::array::from_fn(|i| i as u8 ^ (bytes - 1)));
    }

    /// Stores the first `1 << size` bytes of the vector on the stack.
    pub(super) fn store_lane(&mut self, size: usize) {
        self.asm.store_lane(size as u32, self.base);
        self.stored();
    }

    /// The first number of the vector on the stack, for a slow write.
    pub(super) fn first_long(&mut self, size: usize) {
        if size == 3 {
            self.asm.lane(simd::I64X2_EXTRACT, 0);
        } else {
            self.asm.lane(simd::I32X4_EXTRACT, 0);
            self.asm.op(op::I64_EXTEND_U);
        }
    }
}
