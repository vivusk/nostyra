//! Quantized loads and stores, and singles on their way to memory. Between memory and
//! `VALUE` the first number of a pair is the upper half.

use std::mem::offset_of;

use super::arithmetic::Alu;
use super::asm::{Cond, Place};
use super::cold::Cold;
use super::stubs::{field, AT, VALUE};
use super::translate::Translator;
use super::vector::{NOT_THE_SAME, NUMBERS};
use crate::cpu::Cpu;
use crate::interp::Op;
use crate::jit::regs::Reg;

/// A format as its register has it.
#[derive(Clone, Copy)]
struct Format {
    kind: u32,
    /// Two to the power of this is what numbers are multiplied by on this way.
    exponent: i32,
    one: bool,
}

impl Format {
    /// Kinds below 4 are plain singles.
    fn plain(self) -> bool {
        self.kind < 4
    }

    /// What the access has, as `1 << size` bytes.
    fn size(self) -> usize {
        let each = match self.kind {
            4 | 6 => 0,
            5 | 7 => 1,
            _ => 2,
        };
        each + usize::from(!self.one)
    }
}

impl Translator<'_> {
    /// The first number of `s` as `stfs` stores it, into `VALUE`: a number that is a
    /// single already just changes its form, any other loses bits without rounding.
    pub(super) fn single_bits(&mut self, s: Reg) {
        self.asm.cvtsd2ss(0, s, s);
        self.asm.cvtss2sd(1, 0, 0);
        self.asm.word_of(VALUE, 0);
        self.asm.ucomisd(1, s);
        let holes = vec![
            self.asm.jump_if(Cond::NotEqual),
            self.asm.jump_if(Cond::Parity),
        ];
        self.cold.push(Cold::Cut {
            holes,
            back: self.asm.here(),
            from: s,
            pair: false,
        });
    }

    fn pair_bits(&mut self, s: Reg) {
        self.asm.cvtpd2ps(0, s);
        self.asm.cvtps2pd(1, 0);
        self.asm.compare_pd(1, 1, s, NOT_THE_SAME);
        self.asm.double_of(VALUE, 0);
        self.asm.testpd(1, 1);
        let holes = vec![self.asm.jump_if(Cond::NotEqual)];
        self.asm.rotate_right(true, VALUE, VALUE, 32);
        self.cold.push(Cold::Cut {
            holes,
            back: self.asm.here(),
            from: s,
            pair: true,
        });
    }

    /// `psq_l`, `psq_st` and their kin at the address in `AT`.
    pub(super) fn quantized(
        &mut self,
        op: &Op,
        write: bool,
        one: bool,
        number: usize,
        update: bool,
    ) {
        let register = self.console.cpu.gqr[number];
        let half = if write { register } else { register >> 16 };
        let exponent = ((half >> 8 & 0x3F) as i32) << 26 >> 26;
        let format = Format {
            kind: half & 7,
            exponent: if write { exponent } else { -exponent },
            one,
        };
        let a = update.then(|| self.change(op.a()));
        let d = self.float(op.d(), write, !write);
        let checked = self.formats_checked >> number & 1 != 0;
        let hole = (!checked).then(|| {
            // Translated for this format; with another the interpreter does it.
            let place = field(offset_of!(Cpu, gqr) + 4 * number);
            self.asm.alu_const(Alu::Cmp, place, register);
            self.asm.jump_if(Cond::NotEqual)
        });
        if write {
            self.quantize(d, format);
            self.store_value(format.size());
        } else {
            self.load_value(format.size());
            self.unquantize(d, format);
        }
        if let Some(a) = a {
            self.asm.mov(a, AT);
        }
        if let Some(hole) = hole {
            let addresses = self.held_from(0);
            let base = |held: &(usize, Reg)| held.0 == op.a() && update;
            let used = |held: &(usize, Reg)| held.0 == op.a() || held.0 == op.b();
            let gives = addresses.iter().copied().filter(used).collect();
            let takes = addresses.iter().copied().filter(base).collect();
            let pair = vec![(op.d(), d)];
            let loaded = if write { vec![] } else { pair.clone() };
            self.lend_if(vec![hole], op.0, (gives, pair), (takes, loaded));
            self.formats_checked |= 1 << number;
        }
    }

    /// Numbers in `VALUE` become a pair.
    fn unquantize(&mut self, d: Reg, format: Format) {
        let one = Place::Code(self.stubs.constants.one);
        let scale = self.stubs.constants.scale(format.exponent);
        let asm = &mut self.asm;
        asm.movq(0, VALUE);
        match format.kind {
            4 => asm.pmovzxbd(0, 0),
            5 => asm.pmovzxwd(0, 0),
            6 => asm.pmovsxbd(0, 0),
            7 => asm.pmovsxwd(0, 0),
            _ => {}
        }
        if !format.one {
            asm.swap_words(0, 0);
        }
        if !format.plain() {
            asm.cvtdq2ps(0, 0);
            if format.exponent != 0 {
                asm.broadcastss(1, scale);
                asm.mulps(0, 0, 1);
            }
        }
        asm.cvtps2pd(d, 0);
        if format.one {
            asm.movhpd(d, d, one);
        }
    }

    /// A pair becomes numbers in `VALUE`.
    fn quantize(&mut self, s: Reg, format: Format) {
        if format.plain() {
            return if format.one {
                self.single_bits(s);
            } else {
                self.pair_bits(s);
            };
        }
        let scale = self.stubs.constants.scale(format.exponent);
        let limit = self.stubs.constants.limit(format.kind);
        let asm = &mut self.asm;
        asm.cvtpd2ps(0, s);
        if format.exponent != 0 {
            asm.broadcastss(1, scale);
            asm.mulps(0, 0, 1);
        }
        let signed = format.kind >= 6;
        if signed {
            // What is no number becomes 0. Without a sign, it does so by itself.
            asm.compare_ps(1, 0, 0, NUMBERS);
            asm.andps(0, 0, 1);
        }
        // Numbers over the limit; those that are too low stay so in every step. If either
        // operand is no number, the second comes out.
        asm.load_pair(1, limit);
        asm.minps(0, 1, 0);
        asm.cvttps2dq(0, 0);
        if !format.one {
            asm.swap_words(0, 0);
        }
        match format.kind {
            4 => {
                asm.packusdw(0, 0, 0);
                asm.packuswb(0, 0, 0);
            }
            5 => asm.packusdw(0, 0, 0),
            6 => {
                asm.packssdw(0, 0, 0);
                asm.packsswb(0, 0, 0);
            }
            _ => asm.packssdw(0, 0, 0),
        }
        asm.word_of(VALUE, 0);
    }
}
