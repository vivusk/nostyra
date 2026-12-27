//! Loads and stores, but for what floating-point numbers become on their way.

use super::arithmetic::Alu;
use super::asm::{Cond, Hole, Place, RAX};
use super::cold::Holds;
use super::stubs::{ram, AT, PLACE, VALUE};
use super::translate::{gpr, Translator};
use crate::blocks::NEAR;
use crate::interp::Op;

impl Translator<'_> {
    /// The address of a load or store with a displacement goes into `AT`.
    pub(super) fn displaced(&mut self, op: &Op, offset: u32) {
        if op.a() == 0 {
            self.asm.set(AT, offset);
        } else {
            let a = self.read(op.a());
            self.asm.lea(AT, Place::At(a, offset as i32));
        }
    }

    pub(super) fn indexed(&mut self, op: &Op) {
        let b = self.read(op.b());
        if op.a() == 0 {
            self.asm.mov(AT, b);
        } else {
            let a = self.read(op.a());
            self.asm.lea(AT, Place::Sum(a, b, 0));
        }
    }

    /// Checks the address in `AT`: main memory goes on with its place in `PLACE`. All
    /// registers of the instruction must have been asked for before.
    pub(super) fn check(&mut self) -> Hole {
        // Addresses below are surely in memory, with room for a whole `lmw` or `dcbz`.
        const LIMIT: u32 = crate::model::RAM_BYTES as u32 - 256;
        self.asm.mov(PLACE, AT);
        self.asm.alu_const(Alu::And, PLACE, 0x3FFF_FFFF);
        self.asm.alu_const(Alu::Cmp, PLACE, LIMIT);
        self.asm.jump_if(Cond::NotBelow)
    }

    /// `kind` is the primary opcode without its update bit.
    pub(super) fn access(&mut self, op: &Op, kind: u32, update: bool, indexed: bool) {
        let (write, size) = match kind {
            32 => (false, 2),
            34 => (false, 0),
            36 => (true, 2),
            38 => (true, 0),
            40 | 42 => (false, 1),
            _ => (true, 1),
        };
        if indexed {
            self.indexed(op);
        } else {
            self.displaced(op, op.simm());
        }
        let a = update.then(|| self.change(op.a()));
        if write {
            let s = self.read(op.d());
            let hole = self.check();
            if size == 0 {
                self.asm.store(0, ram(0), s);
            } else {
                self.asm.store_turned(size, ram(0), s);
            }
            self.slow(hole, true, size, Holds::Integer(s));
        } else {
            let d = self.write(op.d());
            match size {
                0 => {
                    let hole = self.check();
                    self.asm.zero_byte(d, ram(0));
                    self.slow(hole, false, 0, Holds::Integer(d));
                }
                1 => {
                    self.load_value(1);
                    if kind == 42 {
                        self.asm.sign_half(d, VALUE);
                    } else {
                        self.asm.zero_half(d, VALUE);
                    }
                }
                _ => {
                    let hole = self.check();
                    self.asm.load_turned(2, d, ram(0));
                    self.slow(hole, false, 2, Holds::Integer(d));
                }
            }
        }
        if let Some(a) = a {
            self.asm.mov(a, AT);
        }
    }

    /// `lmw` and `stmw`. Registers that have no place here go from memory to memory.
    pub(super) fn multiple(&mut self, op: &Op, load: bool) {
        self.displaced(op, op.simm());
        let held = self.held_from(op.d());
        let mut gives = held.clone();
        if op.a() != 0 {
            gives.push((op.a(), self.read(op.a())));
        }
        let hole = self.check();
        for number in op.d()..32 {
            let place = ram(4 * (number - op.d()));
            let reg = held.iter().find(|(n, _)| *n == number).map(|held| held.1);
            match (load, reg) {
                (true, Some(_)) => {
                    let reg = self.write(number);
                    self.asm.load_turned(2, reg, place);
                }
                (true, None) => {
                    self.asm.load_turned(2, VALUE, place);
                    self.asm.store(2, gpr(number), VALUE);
                }
                (false, Some(reg)) => self.asm.store_turned(2, place, reg),
                (false, None) => {
                    self.asm.mov(VALUE, gpr(number));
                    self.asm.store_turned(2, place, VALUE);
                }
            }
        }
        let takes = if load { held } else { Vec::new() };
        self.lend_if(vec![hole], op.0, (gives, vec![]), (takes, vec![]));
    }

    /// `dcbz`. The interpreter does it for lines so near that this code may be in them.
    pub(super) fn clear_line(&mut self, op: &Op) {
        self.indexed(op);
        self.asm.alu_const(Alu::And, AT, !31);
        self.asm.mov(RAX, AT);
        self.asm.alu_const(Alu::And, RAX, NEAR);
        self.asm.alu_const(Alu::Cmp, RAX, self.pc & NEAR);
        let own = self.asm.jump_if(Cond::Equal);
        let hole = self.check();
        self.asm.xorpd(0, 0, 0);
        self.asm.store_pair(ram(0), 0);
        self.asm.store_pair(ram(16), 0);
        let mut gives = vec![(op.b(), self.read(op.b()))];
        if op.a() != 0 {
            gives.push((op.a(), self.read(op.a())));
        }
        self.lend_if(vec![own, hole], op.0, (gives, vec![]), Default::default());
    }

    /// `VALUE` to the address in `AT`, `1 << size` bytes.
    pub(super) fn store_value(&mut self, size: usize) {
        let hole = self.check();
        if size == 0 {
            self.asm.store(0, ram(0), VALUE);
        } else {
            self.asm.store_turned(size, ram(0), VALUE);
        }
        self.slow(hole, true, size, Holds::Value);
    }

    pub(super) fn load_value(&mut self, size: usize) {
        let hole = self.check();
        if size == 0 {
            self.asm.zero_byte(VALUE, ram(0));
        } else {
            self.asm.load_turned(size, VALUE, ram(0));
        }
        self.slow(hole, false, size, Holds::Value);
    }
}
