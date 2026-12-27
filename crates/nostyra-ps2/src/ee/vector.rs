//! The first vector unit as a coprocessor: its instructions one at a time, without
//! pipelines.

use super::cpu::Quad;
use super::op::Op;
use crate::console::Console;
use crate::vu::lower::divided;
use crate::vu::pair::Word;
use crate::vu::upper::{flags_of, put};

/// The lower instructions of a program that a word of the main processor stands for.
const LOWER: u32 = 0x8000_0000;

impl Console {
    pub(super) fn vector_unit(&mut self, op: Op) {
        let (rt, number) = (op.rt(), op.rd());
        match op.rs() {
            1 => {
                let value = Quad::from_words(self.vu0.vf[number]);
                self.cpu.set_quad(rt, value);
            }
            2 => {
                let value = self.vector_control(number);
                self.cpu.set32(rt, value);
            }
            5 => {
                let value = self.cpu.gpr[rt].words();
                self.vu0.set_vector(number, value);
            }
            6 => {
                let value = self.cpu.r32(rt);
                self.set_vector_control(number, value);
            }
            16.. => self.vector_instruction(Word(op.0 & 0x01FF_FFFF)),
            _ => self.stray(op.0),
        }
    }

    fn vector_control(&mut self, number: usize) -> u32 {
        let vu = &self.vu0;
        match number {
            0..=15 => vu.vi[number],
            16 | 17 => {
                if !vu.status_wanted {
                    self.vu0.status_wanted = true;
                    self.vu0.looks_known = false;
                    self.jit.programs_changed(0);
                }
                if number == 16 {
                    self.vu0.status
                } else {
                    self.vu0.mac
                }
            }
            18 => vu.clip,
            20 => vu.r,
            21 => vu.i,
            22 => vu.q,
            26 => vu.pc,
            // Which units run: the first never does when the main processor looks.
            29 => u32::from(self.ask_vu1_busy()) << 8,
            _ => 0,
        }
    }

    fn set_vector_control(&mut self, number: usize, value: u32) {
        let vu = &mut self.vu0.reg;
        match number {
            1..=15 => vu.vi[number] = value & 0xFFFF,
            16 => vu.status = vu.status & 0x3F | value & crate::vu::status::STICKY,
            18 => vu.clip = value & 0xFF_FFFF,
            20 => vu.r = 0x3F80_0000 | value & 0x7F_FFFF,
            21 => vu.i = value,
            22 => vu.q = value,
            27 => self.vu0_start = value & 0xFFFF,
            31 => self.start_vu1(value & 0xFFFF),
            _ => {}
        }
    }

    pub fn vector_instruction(&mut self, op: Word) {
        match op.number() {
            48..=53 | 112..=119 | 124..=131 => self.vector_lower(op),
            56 => self.run_vu0(op.0 >> 6 & 0x7FFF),
            57 => self.run_vu0(self.vu0_start),
            95 => {
                let vu = &mut self.vu0.reg;
                vu.clip = (vu.clip << 6 | vu.clipped(op)) & 0xFF_FFFF;
            }
            120..=122 => {
                let vu = &mut self.vu0;
                let (s, t) = (vu.vf[op.fs()][op.fsf()], vu.vf[op.ft()][op.ftf()]);
                let (value, bits) = divided(op, s, t);
                vu.reg.q = value;
                vu.set_division(bits);
            }
            // nop, waitq
            111 | 123 => {}
            number => {
                let vu = &mut self.vu0;
                let Some(calculated) = vu.reg.calculate(op) else {
                    return self.stray(op.0);
                };
                let fields = op.fields();
                if calculated.accumulator {
                    put(&mut vu.reg.acc, fields, &calculated.value);
                } else {
                    let to = if number < 64 { op.fd() } else { op.ft() };
                    vu.write_vector((to as u8, fields as u8), &calculated.value);
                }
                if !matches!(number, 16..=23 | 29 | 31 | 43 | 47 | 80..=87 | 93) {
                    vu.set_flags(flags_of(&calculated.value, fields));
                }
            }
        }
    }

    fn vector_lower(&mut self, op: Word) {
        let pair = crate::vu::pair::Pair::new(0x2FF, op.0 | LOWER);
        let result = self.vu0.lower(Word(pair.lower));
        if let Some(value) = result.vector {
            self.vu0.write_vector(pair.writes[1], &value);
        }
        if let (Some(value), true) = (result.integer, pair.integer_written != 0) {
            let number = pair.integer_written.trailing_zeros() as usize;
            self.vu0.reg.vi[number] = value;
        }
    }
}
