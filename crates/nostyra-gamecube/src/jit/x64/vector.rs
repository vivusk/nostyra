//! Writes x86-64 instructions for floating point and vectors, all in the newer form with
//! three operands.

use super::asm::{Asm, Place, Vex};
use crate::jit::regs::Reg;

/// One method per instruction `d = a op b`, where `b` may be in memory.
macro_rules! three {
    ($($name:ident $prefix:literal $table:literal $opcode:literal)*) => {
        $(pub fn $name(&mut self, d: Reg, a: Reg, b: impl Into<Place>) {
            self.vex(Vex::new($prefix, $table), $opcode, d, a, b.into(), 0);
        })*
    };
}
/// `d = op from`.
macro_rules! two {
    ($($name:ident $prefix:literal $table:literal $opcode:literal)*) => {
        $(pub fn $name(&mut self, d: Reg, from: impl Into<Place>) {
            self.vex(Vex::new($prefix, $table), $opcode, d, 0, from.into(), 0);
        })*
    };
}
/// `d = a * b + d` or `- d`.
macro_rules! fused {
    ($($name:ident $opcode:literal)*) => {
        $(pub fn $name(&mut self, d: Reg, a: Reg, b: Reg) {
            self.vex(Vex::new(1, 2).wide(true), $opcode, d, a, b.into(), 0);
        })*
    };
}

/// What `compare_*` looks for: this holds only for numbers,
pub const NOT_ABOVE: u8 = 18;
/// this also if either is no number,
pub const NOT_THE_SAME: u8 = 4;
/// and these tell whether either is no number, or both are.
pub const NO_NUMBER: u8 = 3;
pub const NUMBERS: u8 = 7;

impl Asm {
    // Names end in `sd` for one double, `pd` for two, `ss` for one single, `ps` for four.
    three! {
        addsd 3 1 0x58 mulsd 3 1 0x59 subsd 3 1 0x5C minsd 3 1 0x5D divsd 3 1 0x5E
        sqrtsd 3 1 0x51
        addpd 1 1 0x58 mulpd 1 1 0x59 subpd 1 1 0x5C divpd 1 1 0x5E
        mulps 0 1 0x59 minps 0 1 0x5D
        xorpd 1 1 0x57 andpd 1 1 0x54 orpd 1 1 0x56 andps 0 1 0x54
        cvtsd2ss 3 1 0x5A cvtss2sd 2 1 0x5A
        // The first of both, the second of both; the second of `a` with a first from memory.
        unpcklpd 1 1 0x14 unpckhpd 1 1 0x15 movhpd 1 1 0x16
        packusdw 1 2 0x2B packssdw 1 1 0x6B packuswb 1 1 0x67 packsswb 1 1 0x63
    }
    two! {
        sqrtpd 1 1 0x51 cvtpd2ps 1 1 0x5A cvtps2pd 0 1 0x5A
        cvtdq2ps 0 1 0x5B cvttps2dq 2 1 0x5B
        // Into a register for integers.
        cvttsd2si 3 1 0x2C
        // Both lanes from the first; all four from memory.
        movddup 3 1 0x12 broadcastss 1 2 0x18
        ucomisd 1 1 0x2E testpd 1 2 0x0F
        load_pair 0 1 0x10 load_double 3 1 0x10
        pmovzxbd 1 2 0x31 pmovsxbd 1 2 0x21 pmovzxwd 1 2 0x33 pmovsxwd 1 2 0x23
        // From a register for integers; zeros go above.
        movd 1 1 0x6E
    }
    fused! {
        fmadd_sd 0xB9 fmsub_sd 0xBB fmadd_pd 0xB8 fmsub_pd 0xBA
    }

    pub fn mov_pair(&mut self, d: Reg, from: Reg) {
        if d != from {
            self.vex(Vex::new(0, 1), 0x28, d, 0, from.into(), 0);
        }
    }

    pub fn store_pair(&mut self, to: Place, from: Reg) {
        self.vex(Vex::new(0, 1), 0x11, from, 0, to, 0);
    }

    /// The first of `first` and the second of `second`.
    pub fn first_and_second(&mut self, d: Reg, first: Reg, second: Reg) {
        self.vex(Vex::new(3, 1), 0x10, d, second, first.into(), 0);
    }

    /// The first or second of `a` (`which & 1`) and of `b` (`which & 2`).
    pub fn shufpd(&mut self, d: Reg, a: Reg, b: Reg, which: u8) {
        self.vex(Vex::new(1, 1), 0xC6, d, a, b.into(), 1);
        self.bytes(&[which]);
    }

    /// Changes places of the lowest two of four parts.
    pub fn swap_words(&mut self, d: Reg, from: Reg) {
        self.vex(Vex::new(1, 1), 0x70, d, 0, from.into(), 1);
        self.bytes(&[0b11_10_00_01]);
    }

    /// All ones where the comparison holds, else 0.
    pub fn compare_sd(&mut self, d: Reg, a: Reg, b: Reg, what: u8) {
        self.compare(3, d, a, b, what);
    }

    pub fn compare_pd(&mut self, d: Reg, a: Reg, b: Reg, what: u8) {
        self.compare(1, d, a, b, what);
    }

    pub fn compare_ps(&mut self, d: Reg, a: Reg, b: Reg, what: u8) {
        self.compare(0, d, a, b, what);
    }

    fn compare(&mut self, prefix: u8, d: Reg, a: Reg, b: Reg, what: u8) {
        self.vex(Vex::new(prefix, 1), 0xC2, d, a, b.into(), 1);
        self.bytes(&[what]);
    }

    /// Numbers of `yes` where `mask` has its highest bit, else of `no`.
    pub fn choose_pd(&mut self, d: Reg, no: Reg, yes: Reg, mask: Reg) {
        self.vex(Vex::new(1, 3), 0x4B, d, no, yes.into(), 1);
        self.bytes(&[(mask as u8) << 4]);
    }

    /// 64 bits from a register for integers; zeros go above.
    pub fn movq(&mut self, d: Reg, from: Reg) {
        self.vex(Vex::new(1, 1).wide(true), 0x6E, d, 0, from.into(), 0);
    }

    /// 32 or 64 bits into a register for integers.
    pub fn word_of(&mut self, d: Reg, from: Reg) {
        self.vex(Vex::new(1, 1), 0x7E, from, 0, d.into(), 0);
    }

    pub fn double_of(&mut self, d: Reg, from: Reg) {
        self.vex(Vex::new(1, 1).wide(true), 0x7E, from, 0, d.into(), 0);
    }

    /// `d` gets the first number from a register for integers.
    pub fn insert_first(&mut self, d: Reg, from: Reg) {
        self.vex(Vex::new(1, 3).wide(true), 0x22, d, d, from.into(), 1);
        self.bytes(&[0]);
    }
}
