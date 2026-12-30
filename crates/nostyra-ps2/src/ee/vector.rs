//! The first vector unit as a coprocessor: its instructions one at a time, without
//! pipelines.

use super::cpu::Quad;
use super::op::Op;
use crate::console::Console;
use crate::vu::lower::{divided, kind_of};
use crate::vu::pair::Word;
use crate::vu::upper::{flags_of, put, Upper};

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
        macro_rules! all {
            ($($number:literal)*) => { [$(Console::numbered::<$number>),*] };
        }
        /// One function for each number: matrices are made of these, one by one.
        #[rustfmt::skip]
        const ALL: [fn(&mut Console, Word); 132] = all!(
            0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31
            32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60
            61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89
            90 91 92 93 94 95 96 97 98 99 100 101 102 103 104 105 106 107 108 109 110 111 112 113
            114 115 116 117 118 119 120 121 122 123 124 125 126 127 128 129 130 131
        );
        match ALL.get(op.number() as usize) {
            Some(run) => run(self, op),
            None => self.stray(op.0),
        }
    }

    fn numbered<const NUMBER: u32>(&mut self, op: Word) {
        match NUMBER {
            48..=53 | 112..=119 | 124..=131 => {
                let op = Word(op.0 | LOWER);
                self.vu0.lower(kind_of(op), op);
            }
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
                let upper = Upper {
                    s: op.fs() as u8,
                    t: op.ft() as u8,
                    ..const { Upper::of(NUMBER) }
                };
                let Some(value) = vu.reg.calculate(&upper) else {
                    return self.stray(op.0);
                };
                let fields = op.fields();
                if upper.accumulator {
                    put(&mut vu.reg.acc, fields, &value);
                } else {
                    let to = if number < 64 { op.fd() } else { op.ft() };
                    vu.write_vector((to as u8, fields as u8), &value);
                }
                if !matches!(number, 16..=23 | 29 | 31 | 43 | 47 | 80..=87 | 93) {
                    vu.set_flags(flags_of(&value, fields));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers go further than those of the upper instructions.
    #[test]
    fn random_numbers_are_the_last_instructions() {
        let mut console = Console::new();
        console.vu0.vf[1] = [0x1234, 0, 0, 0];
        let group = |number: u32| 60 | number & 3 | ((number - 64) >> 2) << 6;
        // vrinit R, vf1x; vrget.xyzw vf2, R
        console.vector_instruction(Word(1 << 11 | group(130)));
        assert_eq!(console.vu0.r, 0x3F80_1234);
        console.vector_instruction(Word(15 << 21 | 2 << 16 | group(129)));
        assert_eq!(console.vu0.vf[2], [0x3F80_1234; 4]);
        assert_eq!(console.vu0.vf[0], [0, 0, 0, 0x3F80_0000]);
    }
}
