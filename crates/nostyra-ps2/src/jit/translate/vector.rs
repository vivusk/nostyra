//! The first vector unit's instructions in the main processor's program. See
//! `ee::vector`.

use std::mem::offset_of;

use super::block::Translator;
use super::calculate::{calculate, merge, words, Names, Second};
use super::integers::{VF, VI, VU_ACC};
use super::names::UNIT;
use super::names::VALUE;
use super::names::ZR;
use super::vectors::{V0, V1};
use crate::ee::op::Op;
use crate::vu::pair::Word;
use crate::vu::Registers;

const NAMES: Names = Names {
    vf: VF,
    acc: VU_ACC,
};

impl Translator<'_> {
    pub fn vector_unit(&mut self, op: Op) -> bool {
        let (rt, number) = (op.rt() as u8, op.rd() as u8);
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        match op.rs() {
            1 => {
                if rt != 0 {
                    let s = regs.vectors.read(asm, VF + number);
                    let d = regs.write_quad(asm, rt);
                    asm.mov_q(d, s);
                }
            }
            5 => {
                if number != 0 {
                    let s = regs.read_quad(asm, rt);
                    let d = regs.vectors.write(asm, VF + number, 0);
                    asm.mov_q(d, s);
                }
            }
            2 if number < 16 => {
                if rt != 0 {
                    let s = regs.read32(asm, VI + number);
                    let d = regs.write32(asm, rt);
                    asm.mov(d, s);
                }
            }
            6 if (1..16).contains(&number) => {
                let s = regs.read32(asm, rt);
                let d = regs.write32(asm, VI + number);
                asm.and_const(d, s, 0xFFFF, VALUE);
            }
            16.. => return self.vector_instruction(Word(op.0 & 0x01FF_FFFF)),
            _ => return false,
        }
        true
    }

    fn vector_instruction(&mut self, op: Word) -> bool {
        match op.number() {
            // nop, waitq
            111 | 123 => return true,
            48..=50 | 52 | 53 => return self.vector_integer(op),
            112 | 113 => {
                let regs = &mut self.regs.vectors;
                let asm = &mut self.asm;
                let (s, t) = (VF + op.fs() as u8, VF + op.ft() as u8);
                if op.ft() == 0 {
                    return true;
                }
                let clean = regs.clean(s);
                let mut from = regs.read(asm, s);
                let mut clean_now = clean;
                if op.number() == 113 {
                    asm.ext(V0, from, from, 4);
                    from = V0;
                    clean_now = clean >> 1 | clean << 3 & 8;
                }
                merge(asm, regs, t, from, words(op.fields()), clean_now);
                return true;
            }
            124 if op.it() != 0 => {
                let s = self.regs.vectors.read(&mut self.asm, VF + op.fs() as u8);
                let d = self.regs.write32(&mut self.asm, VI + op.it() as u8);
                self.asm.umov(d, s, op.fsf() as u32);
                self.asm.and_const(d, d, 0xFFFF, VALUE);
                return true;
            }
            125 if op.ft() != 0 => {
                let s = self.regs.read32(&mut self.asm, VI + op.is() as u8);
                self.asm.sxth(VALUE, s);
                self.asm.dup_w(V0, VALUE);
                let to = VF + op.ft() as u8;
                merge(
                    &mut self.asm,
                    &mut self.regs.vectors,
                    to,
                    V0,
                    words(op.fields()),
                    0,
                );
                return true;
            }
            // Loads, stores, division, programs, what looks at `clip`: rare enough.
            _ => {}
        }
        let mut scalar = |asm: &mut crate::jit::machine::asm::Asm, second: Second| {
            let at = if second == Second::Q {
                offset_of!(Registers, q)
            } else {
                offset_of!(Registers, i)
            };
            asm.ldr_s(V1, UNIT, at);
            (V1, false)
        };
        let regs = &mut self.regs.vectors;
        let Some(result) = calculate(&mut self.asm, regs, &NAMES, op, &mut scalar) else {
            return false;
        };
        if !matches!(op.number(), 16..=23 | 29 | 31 | 43 | 47 | 80..=87 | 93) {
            self.note_flags(&result);
        }
        true
    }

    fn vector_integer(&mut self, op: Word) -> bool {
        let (is, it, id) = (op.is() as u8, op.it() as u8, op.id() as u8);
        let to = if op.number() == 50 { it } else { id };
        if to == 0 {
            return true;
        }
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        let s = regs.read32(asm, VI + is);
        let t = regs.read32(asm, VI + it);
        let d = regs.write32(asm, VI + to);
        match op.number() {
            48 => asm.add(d, s, t),
            49 => asm.sub(d, s, t),
            50 => {
                let value = ((op.0 << 21) as i32 >> 27) as u32;
                asm.add_const(d, s, value, VALUE);
            }
            52 => asm.and(d, s, t),
            _ => asm.orr(d, s, t),
        }
        asm.and_const(d, d, 0xFFFF, ZR);
        true
    }
}
