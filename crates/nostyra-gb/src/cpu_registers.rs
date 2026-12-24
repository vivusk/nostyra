//! The processor's registers and what its arithmetic does to them.

use nostyra_core_kit::{StateCodec, StateItem};

const ZERO: u8 = 0x80;
const SUBTRACT: u8 = 0x40;
const HALF_CARRY: u8 = 0x20;
const CARRY: u8 = 0x10;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Registers {
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
    /// Flags in the form they come out of a calculation: the zero flag is set if this is 0,
    /// carry is 0 or 1, and the half carry is bit 4 of `half`.
    result: u8,
    pub carry: u8,
    half: u8,
    subtracted: bool,
    /// The instruction after EI is running.
    pub enabling: bool,
}

impl StateItem for Registers {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let mut flags = self.flags();
        codec.field("a", &mut self.a);
        codec.field("flags", &mut flags);
        codec.field("b", &mut self.b);
        codec.field("c", &mut self.c);
        codec.field("d", &mut self.d);
        codec.field("e", &mut self.e);
        codec.field("h", &mut self.h);
        codec.field("l", &mut self.l);
        codec.field("sp", &mut self.sp);
        codec.field("pc", &mut self.pc);
        self.set_flags(flags);
    }
}

impl Registers {
    #[inline(always)]
    pub fn bc(&self) -> u16 {
        u16::from_be_bytes([self.b, self.c])
    }

    #[inline(always)]
    pub fn de(&self) -> u16 {
        u16::from_be_bytes([self.d, self.e])
    }

    #[inline(always)]
    pub fn hl(&self) -> u16 {
        u16::from_be_bytes([self.h, self.l])
    }

    #[inline(always)]
    pub fn set_bc(&mut self, value: u16) {
        [self.b, self.c] = value.to_be_bytes();
    }

    #[inline(always)]
    pub fn set_de(&mut self, value: u16) {
        [self.d, self.e] = value.to_be_bytes();
    }

    #[inline(always)]
    pub fn set_hl(&mut self, value: u16) {
        [self.h, self.l] = value.to_be_bytes();
    }

    /// The register an opcode names in its lowest bits; not for `(HL)`.
    #[inline(always)]
    pub fn get(&self, opcode: u8) -> u8 {
        match opcode & 7 {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => self.h,
            5 => self.l,
            _ => self.a,
        }
    }

    #[inline(always)]
    pub fn set(&mut self, opcode: u8, value: u8) {
        *match opcode & 7 {
            0 => &mut self.b,
            1 => &mut self.c,
            2 => &mut self.d,
            3 => &mut self.e,
            4 => &mut self.h,
            5 => &mut self.l,
            _ => &mut self.a,
        } = value;
    }

    #[inline(always)]
    pub fn is_zero(&self) -> bool {
        self.result == 0
    }

    pub fn flags(&self) -> u8 {
        let flag = |on: bool, bit: u8| if on { bit } else { 0 };
        flag(self.result == 0, ZERO)
            | flag(self.subtracted, SUBTRACT)
            | flag(self.half & 0x10 != 0, HALF_CARRY)
            | flag(self.carry != 0, CARRY)
    }

    pub fn set_flags(&mut self, flags: u8) {
        self.result = u8::from(flags & ZERO == 0);
        self.subtracted = flags & SUBTRACT != 0;
        self.half = flags >> 1 & 0x10;
        self.carry = flags >> 4 & 1;
    }

    #[inline(always)]
    fn add_carry(&mut self, value: u8, carry: u8) {
        let sum = u16::from(self.a) + u16::from(value) + u16::from(carry);
        self.carry = (sum >> 8) as u8;
        self.result = sum as u8;
        self.half = self.a ^ value ^ self.result;
        self.subtracted = false;
        self.a = self.result;
    }

    #[inline(always)]
    pub fn add(&mut self, value: u8) {
        self.add_carry(value, 0);
    }

    #[inline(always)]
    pub fn adc(&mut self, value: u8) {
        self.add_carry(value, self.carry);
    }

    #[inline(always)]
    fn compare(&mut self, value: u8, carry: u8) {
        let rest = u16::from(self.a)
            .wrapping_sub(value.into())
            .wrapping_sub(carry.into());
        self.carry = (rest >> 8) as u8 & 1;
        self.result = rest as u8;
        self.half = self.a ^ value ^ self.result;
        self.subtracted = true;
    }

    #[inline(always)]
    pub fn cp(&mut self, value: u8) {
        self.compare(value, 0);
    }

    #[inline(always)]
    pub fn sub(&mut self, value: u8) {
        self.compare(value, 0);
        self.a = self.result;
    }

    #[inline(always)]
    pub fn sbc(&mut self, value: u8) {
        self.compare(value, self.carry);
        self.a = self.result;
    }

    #[inline(always)]
    fn logic(&mut self, result: u8, half: u8) {
        (self.a, self.result) = (result, result);
        (self.carry, self.half, self.subtracted) = (0, half, false);
    }

    #[inline(always)]
    pub fn and(&mut self, value: u8) {
        self.logic(self.a & value, 0x10);
    }

    #[inline(always)]
    pub fn or(&mut self, value: u8) {
        self.logic(self.a | value, 0);
    }

    #[inline(always)]
    pub fn xor(&mut self, value: u8) {
        self.logic(self.a ^ value, 0);
    }

    #[inline(always)]
    pub fn inc(&mut self, value: u8) -> u8 {
        self.result = value.wrapping_add(1);
        self.half = value ^ 1 ^ self.result;
        self.subtracted = false;
        self.result
    }

    #[inline(always)]
    pub fn dec(&mut self, value: u8) -> u8 {
        self.result = value.wrapping_sub(1);
        self.half = value ^ 1 ^ self.result;
        self.subtracted = true;
        self.result
    }

    #[inline(always)]
    pub fn add_hl(&mut self, value: u16) {
        let hl = self.hl();
        let sum = u32::from(hl) + u32::from(value);
        self.carry = (sum >> 16) as u8;
        self.half = ((u32::from(hl ^ value) ^ sum) >> 8) as u8;
        self.subtracted = false;
        self.set_hl(sum as u16);
    }

    pub fn sp_plus(&mut self, offset: u8) -> u16 {
        let low = self.sp as u8;
        let sum = u16::from(low) + u16::from(offset);
        self.carry = (sum >> 8) as u8;
        self.half = low ^ offset ^ sum as u8;
        (self.result, self.subtracted) = (1, false);
        self.sp.wrapping_add_signed(i16::from(offset as i8))
    }

    /// RLCA, RLA (`right` = 0), RRCA and RRA (1), with the bit that comes in.
    #[inline(always)]
    pub fn rotate_a(&mut self, bit: u8, right: u8) {
        let a = self.a;
        (self.a, self.carry) = if right != 0 {
            (a >> 1 | bit << 7, a & 1)
        } else {
            (a << 1 | bit, a >> 7)
        };
        (self.result, self.half, self.subtracted) = (1, 0, false);
    }

    #[inline(always)]
    pub fn set_carry(&mut self, carry: u8) {
        (self.carry, self.half, self.subtracted) = (carry, 0, false);
    }

    #[inline(always)]
    pub fn complement(&mut self) {
        self.a = !self.a;
        (self.half, self.subtracted) = (0x10, true);
    }

    pub fn decimal_adjust(&mut self) {
        let half = self.half & 0x10 != 0;
        let mut correction = 0;
        if half || (!self.subtracted && self.a & 0xF > 9) {
            correction |= 0x06;
        }
        if self.carry != 0 || (!self.subtracted && self.a > 0x99) {
            correction |= 0x60;
            self.carry = 1;
        }
        self.a = if self.subtracted {
            self.a.wrapping_sub(correction)
        } else {
            self.a.wrapping_add(correction)
        };
        (self.result, self.half) = (self.a, 0);
    }

    /// The instructions behind the 0xCB prefix, on a value from anywhere.
    #[inline(always)]
    pub fn prefixed(&mut self, opcode: u8, value: u8) -> u8 {
        let bit = 1 << (opcode >> 3 & 7);
        let (result, carry) = match opcode >> 3 {
            0 => (value.rotate_left(1), value >> 7),
            1 => (value.rotate_right(1), value & 1),
            2 => (value << 1 | self.carry, value >> 7),
            3 => (value >> 1 | self.carry << 7, value & 1),
            4 => (value << 1, value >> 7),
            5 => (value >> 1 | value & 0x80, value & 1),
            6 => (value.rotate_left(4), 0),
            7 => (value >> 1, value & 1),
            8..16 => {
                (self.result, self.half, self.subtracted) = (value & bit, 0x10, false);
                return value;
            }
            16..24 => return value & !bit,
            _ => return value | bit,
        };
        (self.result, self.carry) = (result, carry);
        (self.half, self.subtracted) = (0, false);
        result
    }
}
