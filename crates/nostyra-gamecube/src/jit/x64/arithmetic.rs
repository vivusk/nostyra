//! Writes x86-64 instructions that calculate with integers. All of them change the flags,
//! unless something else is said.

use super::asm::{Asm, Cond, Place, Vex, REPEATED, WIDE, WORD};
use crate::jit::regs::Reg;

/// Operations with a common form, by their numbers there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Alu {
    Add = 0,
    Or = 1,
    Adc = 2,
    Sbb = 3,
    And = 4,
    Sub = 5,
    Xor = 6,
    Cmp = 7,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Shift {
    Left = 4,
    Right = 5,
    RightSigned = 7,
}

impl Asm {
    pub fn alu(&mut self, what: Alu, d: Reg, with: impl Into<Place>) {
        self.plain(WORD, &[(what as u8) << 3 | 3], d, with.into());
    }

    pub fn alu_x(&mut self, what: Alu, d: Reg, with: impl Into<Place>) {
        self.plain(WIDE, &[(what as u8) << 3 | 3], d, with.into());
    }

    /// On 4 bytes in memory.
    pub fn alu_store(&mut self, what: Alu, d: Place, with: Reg) {
        self.plain(WORD, &[(what as u8) << 3 | 1], with, d);
    }

    pub fn alu_const(&mut self, what: Alu, d: impl Into<Place>, value: u32) {
        if let Ok(short) = i8::try_from(value as i32) {
            self.plain(WORD.after(1), &[0x83], what as Reg, d.into());
            self.code.push(short as u8);
        } else {
            self.plain(WORD.after(4), &[0x81], what as Reg, d.into());
            self.bytes(&value.to_le_bytes());
        }
    }

    /// On all 64 bits, with a small constant.
    pub fn alu_x_const(&mut self, what: Alu, d: Reg, value: u32) {
        debug_assert!(value < 1 << 31);
        self.plain(WIDE.after(4), &[0x81], what as Reg, d.into());
        self.bytes(&value.to_le_bytes());
    }

    /// On one byte in memory.
    pub fn alu_byte_const(&mut self, what: Alu, d: Place, value: u8) {
        self.plain(WORD.after(1), &[0x80], what as Reg, d);
        self.code.push(value);
    }

    /// `a & b` into the flags only.
    pub fn test(&mut self, a: Reg, b: Reg) {
        self.plain(WORD, &[0x85], b, a.into());
    }

    pub fn test_byte_const(&mut self, a: Place, value: u8) {
        self.plain(WORD.after(1), &[0xF6], 0, a);
        self.code.push(value);
    }

    /// Leaves the flags alone.
    pub fn not(&mut self, d: Reg) {
        self.plain(WORD, &[0xF7], 2, d.into());
    }

    pub fn neg(&mut self, d: Reg) {
        self.plain(WORD, &[0xF7], 3, d.into());
    }

    /// `rdx:rax / by`; the quotient goes into `rax`, the rest into `rdx`.
    pub fn div(&mut self, by: Reg) {
        self.plain(WORD, &[0xF7], 6, by.into());
    }

    pub fn div_signed(&mut self, by: Reg) {
        self.plain(WORD, &[0xF7], 7, by.into());
    }

    /// The sign of `rax` into all of `rdx`.
    pub fn sign_into_rdx(&mut self) {
        self.code.push(0x99);
    }

    pub fn mul(&mut self, d: Reg, by: Reg) {
        self.plain(WORD, &[0x0F, 0xAF], d, by.into());
    }

    pub fn mul_x(&mut self, d: Reg, by: Reg) {
        self.plain(WIDE, &[0x0F, 0xAF], d, by.into());
    }

    pub fn mul_const(&mut self, d: Reg, a: Reg, value: u32) {
        self.plain(WORD.after(4), &[0x69], d, a.into());
        self.bytes(&value.to_le_bytes());
    }

    pub fn shift_const(&mut self, how: Shift, d: Reg, by: u32) {
        self.plain(WORD.after(1), &[0xC1], how as Reg, d.into());
        self.code.push(by as u8);
    }

    pub fn shift_x_const(&mut self, how: Shift, d: Reg, by: u32) {
        self.plain(WIDE.after(1), &[0xC1], how as Reg, d.into());
        self.code.push(by as u8);
    }

    /// By the lowest bits of `rcx`.
    pub fn rotate_left_by_rcx(&mut self, d: Reg) {
        self.plain(WORD, &[0xD3], 0, d.into());
    }

    /// Shifts by the lowest bits of another register: 6 of them for the forms with 64 bits.
    /// These leave the flags alone.
    pub fn shift_by(&mut self, how: Shift, wide: bool, d: Reg, from: Reg, by: Reg) {
        let prefix = match how {
            Shift::Left => 1,
            Shift::RightSigned => 2,
            _ => 3,
        };
        let vex = Vex::new(prefix, 2).wide(wide);
        self.vex(vex, 0xF7, d, by, from.into(), 0);
    }

    /// Leaves the flags alone.
    pub fn rotate_right(&mut self, wide: bool, d: Reg, from: Reg, by: u32) {
        self.vex(Vex::new(3, 3).wide(wide), 0xF0, d, 0, from.into(), 1);
        self.code.push(by as u8);
    }

    /// `d = !a & b`.
    pub fn and_not(&mut self, d: Reg, a: Reg, b: Reg) {
        self.vex(Vex::new(0, 2), 0xF2, d, a, b.into(), 0);
    }

    pub fn leading_zeros(&mut self, d: Reg, from: Reg) {
        self.plain(REPEATED, &[0x0F, 0xBD], d, from.into());
    }

    // Conditions; these leave the flags alone.

    /// 1 or 0 into a byte in memory.
    pub fn store_if(&mut self, cond: Cond, to: Place) {
        self.plain(WORD, &[0x0F, 0x90 | cond as u8], 0, to);
    }

    pub fn mov_if(&mut self, cond: Cond, d: Reg, from: Reg) {
        self.plain(WORD, &[0x0F, 0x40 | cond as u8], d, from.into());
    }
}
