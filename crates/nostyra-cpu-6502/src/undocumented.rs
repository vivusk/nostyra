//! Instructions the maker never documented but games use. Those that depend on the chip's
//! temperature and maker (ANE, LXA) get their most common result.

use crate::{Bus, Cpu};

impl Cpu {
    /// `compare` for read-modify-write instructions.
    #[inline(always)]
    pub(crate) fn cmp(&mut self, value: u8) {
        self.compare(self.a, value);
    }

    #[inline(always)]
    pub(crate) fn lax(&mut self, value: u8) {
        self.x = value;
        self.lda(value);
    }

    pub(crate) fn anc(&mut self, value: u8) {
        self.and(value);
        self.carry = self.a >> 7;
    }

    pub(crate) fn alr(&mut self, value: u8) {
        self.a = self.lsr(self.a & value);
    }

    /// AND, then ROR with flags from the adder it passes through.
    pub(crate) fn arr<B: Bus>(&mut self, value: u8) {
        let and = self.a & value;
        self.lda(and >> 1 | self.carry << 7);
        self.overflow = (self.a >> 6 ^ self.a >> 5) & 1 != 0;
        if !(B::DECIMAL && self.decimal) {
            self.carry = self.a >> 6 & 1;
            return;
        }
        if (and & 0xF) + (and & 1) > 5 {
            self.a = self.a & 0xF0 | self.a.wrapping_add(6) & 0xF;
        }
        self.carry = u8::from(u16::from(and & 0xF0) + u16::from(and & 0x10) > 0x50);
        if self.carry != 0 {
            self.a = self.a.wrapping_add(0x60);
        }
    }

    pub(crate) fn sbx(&mut self, value: u8) {
        let and = self.a & self.x;
        self.compare(and, value);
        self.x = and.wrapping_sub(value);
    }

    pub(crate) fn las(&mut self, value: u8) {
        self.s &= value;
        self.x = self.s;
        self.lda(self.s);
    }

    pub(crate) fn ane(&mut self, value: u8) {
        self.lda((self.a | 0xEE) & self.x & value);
    }

    /// SHA, SHX, SHY and TAS: the value is ANDed with the high byte of the address before
    /// indexing plus one; if the index carries, the result is the high byte of the address.
    pub(crate) fn store_and_high<B: Bus>(
        &mut self,
        bus: &mut B,
        value: u8,
        base_high: u8,
        (address, clock): (u16, i32),
    ) -> i32 {
        let value = value & base_high.wrapping_add(1);
        let [low, high] = address.to_le_bytes();
        let high = if high == base_high { high } else { value };
        bus.write(u16::from_le_bytes([low, high]), value, clock)
    }
}
