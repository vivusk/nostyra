//! Arithmetic, logic and shifts.

use crate::{Bus, Cpu};

impl Cpu {
    #[inline(always)]
    pub(crate) fn set_nz(&mut self, value: u8) {
        self.zero = value;
        self.negative = value;
    }

    #[inline(always)]
    pub(crate) fn lda(&mut self, value: u8) {
        self.a = value;
        self.set_nz(value);
    }

    #[inline(always)]
    pub(crate) fn ldx(&mut self, value: u8) {
        self.x = value;
        self.set_nz(value);
    }

    #[inline(always)]
    pub(crate) fn ldy(&mut self, value: u8) {
        self.y = value;
        self.set_nz(value);
    }

    #[inline(always)]
    pub(crate) fn ora(&mut self, value: u8) {
        self.lda(self.a | value);
    }

    #[inline(always)]
    pub(crate) fn and(&mut self, value: u8) {
        self.lda(self.a & value);
    }

    #[inline(always)]
    pub(crate) fn eor(&mut self, value: u8) {
        self.lda(self.a ^ value);
    }

    #[inline(always)]
    pub(crate) fn bit(&mut self, value: u8) {
        self.zero = self.a & value;
        self.negative = value;
        self.overflow = value & 0x40 != 0;
    }

    #[inline(always)]
    pub(crate) fn compare(&mut self, register: u8, value: u8) {
        self.carry = u8::from(register >= value);
        self.set_nz(register.wrapping_sub(value));
    }

    #[inline(always)]
    pub(crate) fn adc<B: Bus>(&mut self, value: u8) {
        if B::DECIMAL && self.decimal {
            self.adc_decimal(value);
        } else {
            self.adc_binary(value);
        }
    }

    #[inline(always)]
    pub(crate) fn sbc<B: Bus>(&mut self, value: u8) {
        if B::DECIMAL && self.decimal {
            self.sbc_decimal(value);
        } else {
            self.adc_binary(!value);
        }
    }

    #[inline(always)]
    fn adc_binary(&mut self, value: u8) {
        let sum = u16::from(self.a) + u16::from(value) + u16::from(self.carry);
        let result = sum as u8;
        self.overflow = !(self.a ^ value) & (self.a ^ result) & 0x80 != 0;
        self.carry = (sum >> 8) as u8;
        self.lda(result);
    }

    /// The NMOS chips set Z from the binary sum, N and V before the last correction.
    #[cold]
    fn adc_decimal(&mut self, value: u8) {
        let (a, b) = (u16::from(self.a), u16::from(value));
        let binary = a + b + u16::from(self.carry);
        let mut low = (a & 0xF) + (b & 0xF) + u16::from(self.carry);
        if low > 9 {
            low = ((low + 6) & 0xF) + 0x10;
        }
        let mut sum = (a & 0xF0) + (b & 0xF0) + low;
        self.zero = binary as u8;
        self.negative = sum as u8;
        self.overflow = !(a ^ b) & (a ^ sum) & 0x80 != 0;
        if sum >= 0xA0 {
            sum += 0x60;
        }
        self.carry = u8::from(sum > 0xFF);
        self.a = sum as u8;
    }

    /// All flags are those of the binary difference.
    #[cold]
    fn sbc_decimal(&mut self, value: u8) {
        let (a, b) = (i16::from(self.a), i16::from(value));
        let mut low = (a & 0xF) - (b & 0xF) + i16::from(self.carry) - 1;
        if low < 0 {
            low = ((low - 6) & 0xF) - 0x10;
        }
        let mut difference = (a & 0xF0) - (b & 0xF0) + low;
        if difference < 0 {
            difference -= 0x60;
        }
        self.adc_binary(!value);
        self.a = difference as u8;
    }

    #[inline(always)]
    pub(crate) fn asl(&mut self, value: u8) -> u8 {
        self.carry = value >> 7;
        self.shifted(value << 1)
    }

    #[inline(always)]
    pub(crate) fn lsr(&mut self, value: u8) -> u8 {
        self.carry = value & 1;
        self.shifted(value >> 1)
    }

    #[inline(always)]
    pub(crate) fn rol(&mut self, value: u8) -> u8 {
        let result = value << 1 | self.carry;
        self.carry = value >> 7;
        self.shifted(result)
    }

    #[inline(always)]
    pub(crate) fn ror(&mut self, value: u8) -> u8 {
        let result = value >> 1 | self.carry << 7;
        self.carry = value & 1;
        self.shifted(result)
    }

    #[inline(always)]
    pub(crate) fn inc(&mut self, value: u8) -> u8 {
        self.shifted(value.wrapping_add(1))
    }

    #[inline(always)]
    pub(crate) fn dec(&mut self, value: u8) -> u8 {
        self.shifted(value.wrapping_sub(1))
    }

    #[inline(always)]
    fn shifted(&mut self, result: u8) -> u8 {
        self.set_nz(result);
        result
    }
}
