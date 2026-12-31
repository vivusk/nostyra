//! Writes instructions with vector registers, all in the form with three operands.

use super::writer::{Hard, Place, Vex, Writer};

const fn vex(prefix: u8, table: u8) -> Vex {
    Vex {
        prefix,
        table,
        wide: false,
    }
}

/// `$name(d, n, m)`: the prefix, the table and the opcode.
macro_rules! three {
    ($($name:ident $prefix:literal $table:literal $opcode:literal)*) => {
        $(pub fn $name(&mut self, d: Hard, n: Hard, m: impl Into<Place>) {
            self.vex(vex($prefix, $table), $opcode, d, n, m.into(), 0);
        })*
    };
}
macro_rules! two {
    ($($name:ident $prefix:literal $table:literal $opcode:literal)*) => {
        $(pub fn $name(&mut self, d: Hard, m: impl Into<Place>) {
            self.vex(vex($prefix, $table), $opcode, d, 0, m.into(), 0);
        })*
    };
}
/// With a constant of one byte at the end.
macro_rules! three_by {
    ($($name:ident $prefix:literal $table:literal $opcode:literal)*) => {
        $(pub fn $name(&mut self, d: Hard, n: Hard, m: impl Into<Place>, by: u32) {
            self.vex(vex($prefix, $table), $opcode, d, n, m.into(), 1);
            self.code.push(by as u8);
        })*
    };
}
macro_rules! two_by {
    ($($name:ident $prefix:literal $table:literal $opcode:literal)*) => {
        $(pub fn $name(&mut self, d: Hard, m: impl Into<Place>, by: u32) {
            self.vex(vex($prefix, $table), $opcode, d, 0, m.into(), 1);
            self.code.push(by as u8);
        })*
    };
}
macro_rules! into_memory {
    ($($name:ident $prefix:literal $opcode:literal)*) => {
        $(pub fn $name(&mut self, to: Place, from: Hard) {
            self.vex(vex($prefix, 1), $opcode, from, 0, to, 0);
        })*
    };
}

/// Ways to compare numbers.
pub const EQUAL: u32 = 0;
pub const LESS: u32 = 1;
pub const NOT_LESS: u32 = 13;

impl Writer {
    two! {
        movups 0 1 0x10 movaps 0 1 0x28 movss_load 2 1 0x10 movd 1 1 0x6E
        movshdup 2 1 0x16 movsldup 2 1 0x12 ucomiss 0 1 0x2E movmskps 0 1 0x50
        cvtdq2ps 0 1 0x5B cvttps2dq 2 1 0x5B cvttss2si 2 1 0x2C pbroadcastd 1 2 0x58
        pabsw 1 2 0x1D pabsd 1 2 0x1E pmovmskb 1 1 0xD7
    }
    into_memory! {
        movups_store 0 0x11 movss_store 2 0x11 movlps_store 0 0x13
    }
    three! {
        andps 0 1 0x54 orps 0 1 0x56 xorps 0 1 0x57
        addps 0 1 0x58 mulps 0 1 0x59 subps 0 1 0x5C minps 0 1 0x5D maxps 0 1 0x5F
        addss 2 1 0x58 mulss 2 1 0x59 subss 2 1 0x5C divss 2 1 0x5E sqrtss 2 1 0x51
        fmadd231ss 1 2 0xB9 cvtsi2ss 2 1 0x2A
        movlhps 0 1 0x16 movhlps 0 1 0x12
        pand 1 1 0xDB por 1 1 0xEB pxor 1 1 0xEF
        paddb 1 1 0xFC paddw 1 1 0xFD paddd 1 1 0xFE paddq 1 1 0xD4
        psubb 1 1 0xF8 psubw 1 1 0xF9 psubd 1 1 0xFA psubq 1 1 0xFB
        paddsb 1 1 0xEC paddsw 1 1 0xED psubsb 1 1 0xE8 psubsw 1 1 0xE9
        paddusb 1 1 0xDC paddusw 1 1 0xDD psubusb 1 1 0xD8 psubusw 1 1 0xD9
        pcmpgtb 1 1 0x64 pcmpgtw 1 1 0x65 pcmpgtd 1 1 0x66
        pcmpeqb 1 1 0x74 pcmpeqw 1 1 0x75 pcmpeqd 1 1 0x76
        pmaxsb 1 2 0x3C pmaxsw 1 1 0xEE pmaxsd 1 2 0x3D
        pminsb 1 2 0x38 pminsw 1 1 0xEA pminsd 1 2 0x39
        pminub 1 1 0xDA pminuw 1 2 0x3A pminud 1 2 0x3B pmaxud 1 2 0x3F
        punpcklbw 1 1 0x60 punpcklwd 1 1 0x61 punpckldq 1 1 0x62 punpcklqdq 1 1 0x6C
        punpckhbw 1 1 0x68 punpckhwd 1 1 0x69 punpckhdq 1 1 0x6A punpckhqdq 1 1 0x6D
        packsswb 1 1 0x63 packssdw 1 1 0x6B packuswb 1 1 0x67 packusdw 1 2 0x2B
        pmullw 1 1 0xD5 pmulhw 1 1 0xE5 pshufb 1 2 0x00
    }
    three_by! {
        shufps 0 1 0xC6 cmpps 0 1 0xC2 cmpss 2 1 0xC2 blendps 1 3 0x0C insertps 1 3 0x21
        pblendw 1 3 0x0E palignr 1 3 0x0F
    }
    two_by! {
        permilps 1 3 0x04 pshuflw 3 1 0x70 pshufhw 2 1 0x70
    }

    /// Four or eight bytes of a vector out into a register or memory, and in.
    pub fn extract(&mut self, wide: bool, to: impl Into<Place>, from: Hard, i: u32) {
        let vex = Vex { wide, ..vex(1, 3) };
        self.vex(vex, 0x16, from, 0, to.into(), 1);
        self.code.push(i as u8);
    }

    pub fn insert(&mut self, wide: bool, d: Hard, n: Hard, from: impl Into<Place>, i: u32) {
        let vex = Vex { wide, ..vex(1, 3) };
        self.vex(vex, 0x22, d, n, from.into(), 1);
        self.code.push(i as u8);
    }

    /// The lowest four or eight bytes into a register or memory.
    pub fn lowest(&mut self, wide: bool, to: impl Into<Place>, from: Hard) {
        let vex = Vex { wide, ..vex(1, 1) };
        self.vex(vex, 0x7E, from, 0, to.into(), 0);
    }

    /// The words of `m` where the ones of `by` have a sign, else those of `n`.
    pub fn choose(&mut self, d: Hard, n: Hard, m: impl Into<Place>, by: Hard) {
        self.vex(vex(1, 3), 0x4A, d, n, m.into(), 1);
        self.code.push((by as u8) << 4);
    }

    /// Shifts by a constant; `size` 1 to 3 for parts of 16 to 64 bits, `how` 2 to the
    /// right, 4 to the right with the sign, 6 to the left.
    pub fn shift_parts(&mut self, size: u32, how: Hard, d: Hard, n: Hard, by: u32) {
        self.vex(vex(1, 1), 0x70 | size as u8, how, d, n.into(), 1);
        self.code.push(by as u8);
    }
}
