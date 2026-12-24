//! Arithmetic and its flags.

use super::{A, CARRY, F, HALF, PARITY, SIGN, SUBTRACT, XY, Z80, ZERO};

/// Sign, zero and the two undocumented copies of the result's bits.
pub(super) const SZ: [u8; 256] = flags(false);
/// The same with parity.
pub(super) const SZP: [u8; 256] = flags(true);

const fn flags(parity: bool) -> [u8; 256] {
    let mut table = [0; 256];
    let mut value = 0;
    while value < 256 {
        let mut flags = value as u8 & (SIGN | XY);
        if value == 0 {
            flags |= ZERO;
        }
        if parity && (value as u8).count_ones().is_multiple_of(2) {
            flags |= PARITY;
        }
        table[value] = flags;
        value += 1;
    }
    table
}

impl Z80 {
    #[inline]
    fn add(&mut self, value: u8, carry: u8) {
        let a = self.r[A];
        let sum = u16::from(a) + u16::from(value) + u16::from(carry);
        let result = sum as u8;
        self.r[A] = result;
        self.r[F] = SZ[usize::from(result)]
            | (sum >> 8) as u8
            | (a ^ value ^ result) & HALF
            | ((a ^ !value) & (a ^ result) & 0x80) >> 5;
    }

    /// A minus the value; sets the flags and returns the result.
    #[inline]
    fn subtract(&mut self, value: u8, carry: u8) -> u8 {
        let a = self.r[A];
        let difference = u16::from(a)
            .wrapping_sub(value.into())
            .wrapping_sub(carry.into());
        let result = difference as u8;
        self.r[F] = SZ[usize::from(result)]
            | SUBTRACT
            | (difference >> 8) as u8 & CARRY
            | (a ^ value ^ result) & HALF
            | ((a ^ value) & (a ^ result) & 0x80) >> 5;
        result
    }

    /// ADD, ADC, SUB, SBC, AND, XOR, OR and CP by their numbers.
    #[inline]
    pub(super) fn arithmetic(&mut self, operation: u8, value: u8) {
        let carry = self.r[F] & CARRY;
        match operation & 7 {
            0 => self.add(value, 0),
            1 => self.add(value, carry),
            2 => self.r[A] = self.subtract(value, 0),
            3 => self.r[A] = self.subtract(value, carry),
            4 => {
                self.r[A] &= value;
                self.r[F] = SZP[usize::from(self.r[A])] | HALF;
            }
            5 => {
                self.r[A] ^= value;
                self.r[F] = SZP[usize::from(self.r[A])];
            }
            6 => {
                self.r[A] |= value;
                self.r[F] = SZP[usize::from(self.r[A])];
            }
            _ => {
                self.subtract(value, 0);
                self.r[F] = self.r[F] & !XY | value & XY;
            }
        }
    }

    #[inline]
    pub(super) fn increment(&mut self, value: u8) -> u8 {
        let result = value.wrapping_add(1);
        self.r[F] = self.r[F] & CARRY
            | SZ[usize::from(result)]
            | (value ^ result) & HALF
            | if value == 0x7F { PARITY } else { 0 };
        result
    }

    #[inline]
    pub(super) fn decrement(&mut self, value: u8) -> u8 {
        let result = value.wrapping_sub(1);
        self.r[F] = self.r[F] & CARRY
            | SUBTRACT
            | SZ[usize::from(result)]
            | (value ^ result) & HALF
            | if value == 0x80 { PARITY } else { 0 };
        result
    }

    /// ADD HL,rr: sign, zero and parity stay.
    #[inline]
    pub(super) fn add16(&mut self, a: u16, b: u16) -> u16 {
        let sum = u32::from(a) + u32::from(b);
        let result = sum as u16;
        self.r[F] = self.r[F] & (SIGN | ZERO | PARITY)
            | (sum >> 16) as u8
            | (result >> 8) as u8 & XY
            | ((a ^ b ^ result) >> 8) as u8 & HALF;
        self.wz = a.wrapping_add(1);
        result
    }

    /// ADC HL,rr and SBC HL,rr.
    pub(super) fn carry16(&mut self, a: u16, b: u16, subtract: bool) -> u16 {
        let carry = u32::from(self.r[F] & CARRY);
        let (wide, overflow, flag) = if subtract {
            let wide = u32::from(a).wrapping_sub(b.into()).wrapping_sub(carry);
            (wide, (a ^ b) & (a ^ wide as u16), SUBTRACT)
        } else {
            let wide = u32::from(a) + u32::from(b) + carry;
            (wide, (a ^ !b) & (a ^ wide as u16), 0)
        };
        let result = wide as u16;
        self.r[F] = flag
            | (wide >> 16) as u8 & CARRY
            | (result >> 8) as u8 & (SIGN | XY)
            | if result == 0 { ZERO } else { 0 }
            | ((a ^ b ^ result) >> 8) as u8 & HALF
            | (overflow >> 13) as u8 & PARITY;
        self.wz = a.wrapping_add(1);
        result
    }

    /// DAA: corrects A after adding or subtracting decimal numbers.
    pub(super) fn decimal_adjust(&mut self) {
        let (a, flags) = (self.r[A], self.r[F]);
        let mut correction = 0;
        let mut carry = flags & CARRY;
        if flags & HALF != 0 || a & 0xF > 9 {
            correction = 6;
        }
        if carry != 0 || a > 0x99 {
            correction |= 0x60;
            carry = CARRY;
        }
        let result = if flags & SUBTRACT != 0 {
            a.wrapping_sub(correction)
        } else {
            a.wrapping_add(correction)
        };
        self.r[A] = result;
        self.r[F] = SZP[usize::from(result)] | carry | flags & SUBTRACT | (a ^ result) & HALF;
    }

    /// RLC, RRC, RL, RR, SLA, SRA, SLL and SRL by their numbers.
    #[inline]
    pub(super) fn rotate(&mut self, operation: u8, value: u8) -> u8 {
        let carry = self.r[F] & CARRY;
        let (result, out) = match operation & 7 {
            0 => (value.rotate_left(1), value >> 7),
            1 => (value.rotate_right(1), value & 1),
            2 => (value << 1 | carry, value >> 7),
            3 => (value >> 1 | carry << 7, value & 1),
            4 => (value << 1, value >> 7),
            5 => (value >> 1 | value & 0x80, value & 1),
            6 => (value << 1 | 1, value >> 7),
            _ => (value >> 1, value & 1),
        };
        self.r[F] = SZP[usize::from(result)] | out;
        result
    }

    /// RLCA, RRCA, RLA and RRA: like the above, but sign, zero and parity stay.
    #[inline]
    pub(super) fn rotate_a(&mut self, operation: u8) {
        let kept = self.r[F] & (SIGN | ZERO | PARITY);
        let result = self.rotate(operation & 3, self.r[A]);
        self.r[A] = result;
        self.r[F] = kept | result & XY | self.r[F] & CARRY;
    }
}
