//! The lower instructions of the vector units' programs. See `vu::lower` and `vu::run`.

use std::mem::offset_of;

use super::asm::{Cond, Reg, ZR};
use super::calculate::{merge, words};
use super::integers::UNIT;
use super::stubs::{AT, VALUE};
use super::unit::{UnitTranslator, NUMBER, SPARE};
use super::unit_stubs::{integer, CLIP, DATA, STATE, STATUS};
use super::vectors::{hold, QUOTIENTS, V0, V1, V2};
use crate::float;
use crate::jit::plan::Step;
use crate::jit::units;
use crate::vu::pair::{what, Word, GROUP};
use crate::vu::{status, Registers};

const SIGN: u32 = 0x8000_0000;
const ONE: u32 = 0x3F80_0000;

impl UnitTranslator<'_> {
    /// The name under which the old value of a register is found.
    fn key(&self, number: usize) -> u8 {
        if self.moved == Some(number) {
            SPARE
        } else {
            number as u8
        }
    }

    /// Puts fields of `from` into a register, but for those that the upper instruction
    /// has written meanwhile.
    fn put(&mut self, number: usize, fields: u32, from: Reg, clean: u8) {
        let fields = if self.hidden.0 == number {
            fields & !self.hidden.1
        } else {
            fields
        };
        if number != 0 {
            let to = number as u8;
            merge(
                &mut self.asm,
                &mut self.regs,
                to,
                from,
                words(fields),
                clean,
            );
        }
    }

    pub fn lower(&mut self, step: &Step) {
        let pair = &step.pair;
        let op = Word(pair.lower);
        if pair.is(what::NUMBER) {
            let in_range = pair.lower & 0x7F80_0000;
            let clean = u8::from(in_range != 0 && in_range != 0x7F80_0000);
            let to = self.regs.write(&mut self.asm, NUMBER, clean);
            self.asm.set(VALUE, pair.lower);
            return self.asm.fmov_s_w(to, VALUE);
        }
        if pair.is(what::BRANCH) {
            return self.branch(step, step.leaves_goal);
        }
        if pair.is(what::LOOKS_AT_MAC | what::LOOKS_AT_STATUS | what::LOOKS_AT_CLIP) {
            return self.look_at_flags(step, op);
        }
        if pair.is(what::DIVIDES) {
            return self.divide(op);
        }
        if pair.is(what::ELEMENTARY) {
            self.regs.save(&mut self.asm, op.fs() as u8);
            self.asm.set(AT, op.0);
            self.branch_to(self.stubs.function, true);
            return self.asm.str(VALUE, STATE, units::NEXT_P * 4);
        }
        match op.0 >> 25 {
            0x00 => {
                self.address(op.is(), op.near());
                self.load(op.ft(), op.fields());
            }
            0x01 => {
                self.address(op.it(), op.near());
                self.store(op.fs(), op.fields());
            }
            0x04 => {
                self.address(op.is(), op.near());
                self.load_integer(op.it(), op.fields());
            }
            0x05 => {
                self.address(op.is(), op.near());
                self.store_integer(op.it(), op.fields());
            }
            0x08 => self.add(op.it(), op.is(), op.long()),
            0x09 => self.add(op.it(), op.is(), op.long().wrapping_neg()),
            0x11 => {
                self.asm.set(CLIP, op.0 & 0xFF_FFFF);
                self.asm.str(CLIP, UNIT, offset_of!(Registers, clip));
            }
            0x15 => {
                self.asm.and_const(STATUS, STATUS, 0x3F, VALUE);
                self.asm.set(VALUE, op.flags() & status::STICKY);
                self.asm.orr(STATUS, STATUS, VALUE);
            }
            GROUP => self.group(op),
            _ => {}
        }
    }

    /// The place in data memory, in bytes, into `AT`.
    fn address(&mut self, base: usize, distance: u32) {
        let bits = self.vu.data.len().trailing_zeros();
        if base == 0 {
            let at = distance.wrapping_mul(16) & ((1 << bits) - 1);
            return self.asm.set(AT, at);
        }
        self.asm.add_const(AT, integer(base), distance, VALUE);
        self.asm.ubfiz(AT, AT, 4, bits - 4);
    }

    fn load(&mut self, to: usize, fields: u32) {
        if to == 0 {
            return;
        }
        if fields == 15 && self.hidden.0 != to {
            let reg = self.regs.write(&mut self.asm, to as u8, 0);
            return self.asm.ldr_q_at(reg, DATA, AT);
        }
        self.asm.ldr_q_at(V0, DATA, AT);
        self.put(to, fields, V0, 0);
    }

    fn store(&mut self, from: usize, fields: u32) {
        let key = self.key(from);
        let from = self.regs.read(&mut self.asm, key);
        let asm = &mut self.asm;
        match fields {
            0 => {}
            15 => asm.str_q_at(from, DATA, AT),
            // x; x and y
            8 => asm.str_s_at(from, DATA, AT),
            12 => asm.str_d_at(from, DATA, AT),
            1 | 2 | 4 => {
                let word = 3 - fields.trailing_zeros();
                asm.umov(0, from, word);
                asm.add_const(AT, AT, word * 4, VALUE);
                asm.str_at(0, DATA, AT);
            }
            _ => {
                asm.ldr_q_at(V0, DATA, AT);
                let wanted = words(fields);
                for word in (0..4).filter(|word| wanted >> word & 1 != 0) {
                    asm.ins(V0, word, from, word);
                }
                asm.str_q_at(V0, DATA, AT);
            }
        }
    }

    fn load_integer(&mut self, to: usize, fields: u32) {
        if to == 0 {
            return;
        }
        // The first field that is meant; the last one if none is.
        let word = words(fields).trailing_zeros().min(3);
        self.asm.add_const(AT, AT, word * 4, VALUE);
        self.asm.ldrh_at(integer(to), DATA, AT);
    }

    fn store_integer(&mut self, from: usize, fields: u32) {
        let from = integer(from);
        if fields == 15 {
            self.asm.dup_w(V0, from);
            return self.asm.str_q_at(V0, DATA, AT);
        }
        let wanted = words(fields);
        let mut at = 0;
        for word in (0..4).filter(|word| wanted >> word & 1 != 0) {
            if word != at {
                self.asm.add_const(AT, AT, (word - at) * 4, VALUE);
                at = word;
            }
            self.asm.str_at(from, DATA, AT);
        }
    }

    fn add(&mut self, to: usize, from: usize, value: u32) {
        if to != 0 {
            let to = integer(to);
            self.asm.add_const(to, integer(from), value, VALUE);
            self.asm.uxth(to, to);
        }
    }

    fn group(&mut self, op: Word) {
        let (is, it, id) = (op.is(), op.it(), op.id());
        let fields = op.fields();
        match op.number() {
            48 | 49 | 52 | 53 if id != 0 => {
                let (s, t, d) = (integer(is), integer(it), integer(id));
                match op.number() {
                    48 => self.asm.add(d, s, t),
                    49 => self.asm.sub(d, s, t),
                    52 => self.asm.and(d, s, t),
                    _ => self.asm.orr(d, s, t),
                }
                if op.number() < 52 {
                    self.asm.uxth(d, d);
                }
            }
            50 => self.add(it, is, ((op.0 << 21) as i32 >> 27) as u32),
            112 | 113 => {
                let key = self.key(op.fs());
                let mut from = self.regs.read(&mut self.asm, key);
                let mut clean = self.regs.clean(key);
                if op.number() == 113 {
                    self.asm.ext(V0, from, from, 4);
                    from = V0;
                    clean = clean >> 1 | clean << 3 & 8;
                }
                self.put(op.ft(), fields, from, clean);
            }
            116 => {
                self.address(is, 0);
                self.load(op.ft(), fields);
                self.add(is, is, 1);
            }
            118 => {
                self.address(is, u32::MAX);
                self.add(is, is, u32::MAX);
                self.load(op.ft(), fields);
            }
            117 => {
                self.address(it, 0);
                self.add(it, it, 1);
                self.store(op.fs(), fields);
            }
            119 => {
                self.address(it, u32::MAX);
                self.add(it, it, u32::MAX);
                self.store(op.fs(), fields);
            }
            124 if it != 0 => {
                let key = self.key(op.fs());
                let from = self.regs.read(&mut self.asm, key);
                self.asm.umov(integer(it), from, op.fsf() as u32);
                self.asm.uxth(integer(it), integer(it));
            }
            125 => {
                self.asm.sxth(VALUE, integer(is));
                self.asm.dup_w(V0, VALUE);
                self.put(op.ft(), fields, V0, 0);
            }
            126 => {
                self.address(is, 0);
                self.load_integer(it, fields);
            }
            127 => {
                self.address(is, 0);
                self.store_integer(it, fields);
            }
            128..=131 => self.random(op),
            164 => {
                self.asm.ldr_s(V0, UNIT, offset_of!(Registers, p));
                self.asm.dup(V0, V0, 0);
                self.put(op.ft(), fields, V0, 0);
            }
            168 if it != 0 => self.asm.ldr(integer(it), STATE, units::TOP * 4),
            169 if it != 0 => self.asm.ldr(integer(it), STATE, units::ITOP * 4),
            172 => {
                self.asm.mov(AT, integer(is));
                self.branch_to(self.stubs.kick, true);
            }
            _ => {}
        }
        if matches!(op.number(), 168 | 169) && it != 0 {
            self.asm.uxth(integer(it), integer(it));
        }
    }

    /// `rnext`, `rget`, `rinit`, `rxor`.
    fn random(&mut self, op: Word) {
        let at = offset_of!(Registers, r);
        match op.number() {
            128 | 129 => {
                self.asm.ldr(0, UNIT, at);
                if op.number() == 128 {
                    // See `lower::next_random`.
                    self.asm.lsr_const(1, 0, 22);
                    self.asm.lsr_const(VALUE, 0, 4);
                    self.asm.eor(1, 1, VALUE);
                    self.asm.ubfx(1, 1, 0, 1);
                    self.asm.lsl_const(0, 0, 1);
                    self.asm.orr(0, 0, 1);
                    self.keep_random(at);
                }
                self.asm.dup_w(V0, 0);
                self.put(op.ft(), op.fields(), V0, 0);
            }
            number => {
                let key = self.key(op.fs());
                let from = self.regs.read(&mut self.asm, key);
                self.asm.umov(0, from, op.fsf() as u32);
                if number == 131 {
                    self.asm.ldr(1, UNIT, at);
                    self.asm.eor(0, 0, 1);
                }
                self.keep_random(at);
            }
        }
    }

    /// The lower 23 bits of register 0 become R.
    fn keep_random(&mut self, at: usize) {
        self.asm.ubfx(0, 0, 0, 23);
        self.asm.orr_run(0, 0, ONE);
        self.asm.str(0, UNIT, at);
    }

    /// One field of a register as an operand, in the lowest word of `to`.
    fn field(&mut self, number: usize, word: usize, to: Reg) {
        let key = self.key(number);
        let from = self.regs.read(&mut self.asm, key);
        self.asm.dup(to, from, word as u32);
        if self.regs.clean(key) >> word & 1 == 0 {
            hold(&mut self.asm, to, to);
        }
    }

    /// See `lower::divided`.
    fn divide(&mut self, op: Word) {
        let number = op.number();
        self.field(op.ft(), op.ftf(), V1);
        if number != 121 {
            self.field(op.fs(), op.fsf(), V0);
        }
        let asm = &mut self.asm;
        asm.set(1, 0);
        asm.fcmp_zero(V1);
        if number != 120 {
            asm.set(0, status::INVALID);
            asm.csel(1, 0, 1, Cond::Mi);
            asm.fabs_s(V2, V1);
            asm.fsqrt_s(V2, V2);
        }
        if number != 121 {
            let zero = asm.b_if(Cond::Eq);
            asm.fdiv_s(V2, V0, if number == 120 { V1 } else { V2 });
            let done = asm.b();
            asm.fill_here(zero);
            asm.fcmp_zero(V0);
            asm.set(0, status::INVALID);
            asm.set(1, status::DIVIDED);
            asm.csel(1, 0, 1, Cond::Eq);
            asm.eor_q(V2, V0, V1);
            asm.fmov_w_s(0, V2);
            asm.and_const(0, 0, SIGN, ZR);
            asm.set(VALUE, float::LARGEST);
            asm.orr(0, 0, VALUE);
            asm.fmov_s_w(V2, 0);
            asm.fill_here(done);
        }
        asm.ins(QUOTIENTS, 1, V2, 0);
        asm.str(1, STATE, units::NEXT_FLAGS * 4);
    }

    fn look_at_flags(&mut self, step: &Step, op: Word) {
        let to = step.pair.integer_written.trailing_zeros() as usize & 15;
        if step.pair.integer_written == 0 {
            return;
        }
        let to = integer(to);
        let asm = &mut self.asm;
        let wanted = op.0 & 0xFF_FFFF;
        match op.0 >> 25 {
            kind @ (0x10 | 0x12 | 0x13 | 0x1C) => {
                asm.ldr(0, UNIT, offset_of!(Registers, clip));
                asm.set(1, wanted);
                match kind {
                    0x10 => {
                        asm.cmp(0, 1);
                        asm.cset(to, Cond::Eq);
                    }
                    0x12 => {
                        asm.and(0, 0, 1);
                        asm.cmp_const(0, 0, ZR);
                        asm.cset(to, Cond::Ne);
                    }
                    0x13 => {
                        asm.orr(0, 0, 1);
                        asm.set(1, 0xFF_FFFF);
                        asm.cmp(0, 1);
                        asm.cset(to, Cond::Eq);
                    }
                    _ => asm.and_const(to, 0, 0xFFF, VALUE),
                }
            }
            kind @ (0x14 | 0x16 | 0x17) => {
                asm.and_const(0, STATUS, 0xFFF, VALUE);
                asm.set(1, op.flags());
                match kind {
                    0x14 => {
                        asm.cmp(0, 1);
                        asm.cset(to, Cond::Eq);
                    }
                    0x16 => asm.and(to, 0, 1),
                    _ => asm.orr(to, 0, 1),
                }
            }
            kind => {
                let mask = integer(op.is());
                asm.ldr(0, UNIT, offset_of!(Registers, mac));
                match kind {
                    0x18 => {
                        asm.cmp(0, mask);
                        asm.cset(to, Cond::Eq);
                    }
                    0x1A => asm.and(to, 0, mask),
                    _ => asm.orr(to, 0, mask),
                }
            }
        }
    }
}
