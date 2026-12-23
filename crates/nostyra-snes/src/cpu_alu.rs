//! 65816 arithmetic, logic, shifts, transfers and flag updates.
//!
//! `B8` is the operand width: true for 8-bit accumulator or index operations.

use crate::processor::{Bus, Processor};

impl<B: Bus> Processor<B> {
    #[inline(always)]
    pub(crate) fn set_nz<const B8: bool>(&mut self, value: u16) {
        if B8 {
            self.cpu.zero = value as u8 == 0;
            self.cpu.negative = value & 0x80 != 0;
        } else {
            self.cpu.zero = value == 0;
            self.cpu.negative = value & 0x8000 != 0;
        }
    }

    #[inline(always)]
    pub(crate) fn load<const B8: bool>(&mut self, addr: u32) -> u16 {
        if B8 {
            u16::from(self.read8(addr))
        } else {
            self.read16(addr)
        }
    }

    #[inline(always)]
    pub(crate) fn store<const B8: bool>(&mut self, addr: u32, value: u16) {
        if B8 {
            self.write8(addr, value as u8);
        } else {
            self.write16(addr, value);
        }
    }

    #[inline(always)]
    pub(crate) fn immediate<const B8: bool>(&mut self) -> u16 {
        if B8 {
            u16::from(self.fetch8())
        } else {
            self.fetch16()
        }
    }

    /// Writes the accumulator; an 8-bit write keeps the hidden high byte.
    #[inline(always)]
    pub(crate) fn set_a<const B8: bool>(&mut self, value: u16) {
        self.cpu.a = if B8 {
            self.cpu.a & 0xFF00 | value & 0xFF
        } else {
            value
        };
        self.set_nz::<B8>(value);
    }

    #[inline(always)]
    pub(crate) fn lda<const B8: bool>(&mut self, value: u16) {
        self.set_a::<B8>(value);
    }

    #[inline(always)]
    pub(crate) fn ora<const B8: bool>(&mut self, value: u16) {
        self.set_a::<B8>(self.cpu.a | value);
    }

    #[inline(always)]
    pub(crate) fn and<const B8: bool>(&mut self, value: u16) {
        self.set_a::<B8>(self.cpu.a & value);
    }

    #[inline(always)]
    pub(crate) fn eor<const B8: bool>(&mut self, value: u16) {
        self.set_a::<B8>(self.cpu.a ^ value);
    }

    #[inline(always)]
    pub(crate) fn compare<const B8: bool>(&mut self, register: u16, value: u16) {
        let mask = if B8 { 0xFF } else { 0xFFFF };
        let (register, value) = (register & mask, value & mask);
        self.cpu.carry = register >= value;
        self.set_nz::<B8>(register.wrapping_sub(value));
    }

    #[inline(always)]
    pub(crate) fn cmp<const B8: bool>(&mut self, value: u16) {
        self.compare::<B8>(self.cpu.a, value);
    }

    #[inline(always)]
    pub(crate) fn adc<const B8: bool>(&mut self, value: u16) {
        self.add::<B8, false>(value);
    }

    /// Subtraction is addition of the one's complement.
    #[inline(always)]
    pub(crate) fn sbc<const B8: bool>(&mut self, value: u16) {
        self.add::<B8, true>(!value);
    }

    #[inline(always)]
    fn add<const B8: bool, const SUB: bool>(&mut self, value: u16) {
        let mask: u32 = if B8 { 0xFF } else { 0xFFFF };
        let (a, b) = (u32::from(self.cpu.a) & mask, u32::from(value) & mask);
        let sum = if self.cpu.decimal {
            self.add_decimal::<B8, SUB>(a, b)
        } else {
            a + b + u32::from(self.cpu.carry)
        };
        let sign = mask / 2 + 1;
        if !self.cpu.decimal {
            self.cpu.overflow = !(a ^ b) & (a ^ sum) & sign != 0;
        }
        self.cpu.carry = sum > mask;
        self.set_a::<B8>((sum & mask) as u16);
    }

    /// BCD addition digit by digit; V comes from the last digit before its correction.
    fn add_decimal<const B8: bool, const SUB: bool>(&mut self, a: u32, b: u32) -> u32 {
        let digits = if B8 { 2 } else { 4 };
        let mut carry = u32::from(self.cpu.carry);
        let mut result = 0;
        for digit in 0..digits {
            let shift = digit * 4;
            let mut sum = (a >> shift & 0xF) + (b >> shift & 0xF) + carry;
            if digit == digits - 1 {
                let sign = 8 << shift;
                self.cpu.overflow = !(a ^ b) & (a ^ (sum << shift)) & sign != 0;
            }
            if SUB {
                carry = u32::from(sum > 0xF);
                if carry == 0 {
                    sum = sum.wrapping_sub(6);
                }
            } else {
                carry = u32::from(sum > 9);
                if carry != 0 {
                    sum += 6;
                }
            }
            result |= (sum & 0xF) << shift;
        }
        result | carry << (digits * 4)
    }

    #[inline(always)]
    pub(crate) fn bit<const B8: bool>(&mut self, value: u16) {
        let mask = if B8 { 0xFF } else { 0xFFFF };
        self.cpu.zero = self.cpu.a & value & mask == 0;
        let top = if B8 { value << 8 } else { value };
        self.cpu.negative = top & 0x8000 != 0;
        self.cpu.overflow = top & 0x4000 != 0;
    }

    #[inline(always)]
    pub(crate) fn asl<const B8: bool>(&mut self, value: u16) -> u16 {
        self.cpu.carry = value & if B8 { 0x80 } else { 0x8000 } != 0;
        self.shifted::<B8>(value << 1)
    }

    #[inline(always)]
    pub(crate) fn lsr<const B8: bool>(&mut self, value: u16) -> u16 {
        let value = if B8 { value & 0xFF } else { value };
        self.cpu.carry = value & 1 != 0;
        self.shifted::<B8>(value >> 1)
    }

    #[inline(always)]
    pub(crate) fn rol<const B8: bool>(&mut self, value: u16) -> u16 {
        let carry = u16::from(self.cpu.carry);
        self.cpu.carry = value & if B8 { 0x80 } else { 0x8000 } != 0;
        self.shifted::<B8>(value << 1 | carry)
    }

    #[inline(always)]
    pub(crate) fn ror<const B8: bool>(&mut self, value: u16) -> u16 {
        let value = if B8 { value & 0xFF } else { value };
        let carry = u16::from(self.cpu.carry) << if B8 { 7 } else { 15 };
        self.cpu.carry = value & 1 != 0;
        self.shifted::<B8>(value >> 1 | carry)
    }

    #[inline(always)]
    pub(crate) fn inc<const B8: bool>(&mut self, value: u16) -> u16 {
        self.shifted::<B8>(value.wrapping_add(1))
    }

    #[inline(always)]
    pub(crate) fn dec<const B8: bool>(&mut self, value: u16) -> u16 {
        self.shifted::<B8>(value.wrapping_sub(1))
    }

    #[inline(always)]
    fn shifted<const B8: bool>(&mut self, value: u16) -> u16 {
        self.set_nz::<B8>(value);
        value
    }

    #[inline(always)]
    pub(crate) fn tsb<const B8: bool>(&mut self, value: u16) -> u16 {
        let mask = if B8 { 0xFF } else { 0xFFFF };
        self.cpu.zero = value & self.cpu.a & mask == 0;
        value | self.cpu.a
    }

    #[inline(always)]
    pub(crate) fn trb<const B8: bool>(&mut self, value: u16) -> u16 {
        let mask = if B8 { 0xFF } else { 0xFFFF };
        self.cpu.zero = value & self.cpu.a & mask == 0;
        value & !self.cpu.a
    }

    /// Read-modify-write on memory.
    #[inline(always)]
    pub(crate) fn modify<const B8: bool>(&mut self, addr: u32, op: fn(&mut Self, u16) -> u16) {
        let value = self.load::<B8>(addr);
        self.clock += B::INTERNAL;
        let result = op(self, value);
        self.store::<B8>(addr, result);
    }

    /// Read-modify-write on the accumulator.
    #[inline(always)]
    pub(crate) fn modify_a<const B8: bool>(&mut self, op: fn(&mut Self, u16) -> u16) {
        self.clock += B::INTERNAL;
        let result = op(self, self.cpu.a);
        self.set_a::<B8>(result);
    }

    /// Loads an index register value and sets N and Z.
    #[inline(always)]
    pub(crate) fn index<const B8: bool>(&mut self, value: u16) -> u16 {
        let value = if B8 { value & 0xFF } else { value };
        self.set_nz::<B8>(value);
        value
    }
}
