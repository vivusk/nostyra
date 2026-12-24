//! The processor's registers and what its arithmetic does to the flags.

use nostyra_core_kit::{StateCodec, StateItem};

const ZERO: u8 = 0x80;
const SUBTRACT: u8 = 0x40;
const HALF_CARRY: u8 = 0x20;
const CARRY: u8 = 0x10;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Registers {
    pub a: u8,
    pub flags: Flags,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
    pub sp: u16,
    pub pc: u16,
    /// The instruction after EI is running.
    pub enabling: bool,
}

impl StateItem for Registers {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let mut flags = self.flags.to_byte();
        codec.field("a", &mut self.a);
        codec.field("flags", &mut flags);
        codec.field("bc", &mut self.bc);
        codec.field("de", &mut self.de);
        codec.field("hl", &mut self.hl);
        codec.field("sp", &mut self.sp);
        codec.field("pc", &mut self.pc);
        self.flags = Flags::from_byte(flags);
    }
}

impl Registers {
    /// The register an opcode names in its lowest bits; not for `(HL)`.
    pub fn get(&self, opcode: u8) -> u8 {
        let pair = [self.bc, self.de, self.hl][usize::from(opcode >> 1 & 3).min(2)];
        match opcode & 7 {
            6 | 7 => self.a,
            odd if odd & 1 != 0 => pair as u8,
            _ => (pair >> 8) as u8,
        }
    }

    pub fn set(&mut self, opcode: u8, value: u8) {
        let pair = match opcode & 7 {
            0 | 1 => &mut self.bc,
            2 | 3 => &mut self.de,
            4 | 5 => &mut self.hl,
            _ => {
                self.a = value;
                return;
            }
        };
        *pair = if opcode & 1 != 0 {
            *pair & 0xFF00 | u16::from(value)
        } else {
            *pair & 0xFF | u16::from(value) << 8
        };
    }
}

/// Flags in the form they come out of a calculation. Most are never looked at, so the real
/// bits are only worked out on demand.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Flags {
    /// The result; the zero flag is set if this is 0.
    pub result: u8,
    /// 0 or 1.
    pub carry: u8,
    /// The half carry is bit 4.
    half: u8,
    subtracted: bool,
}

impl Flags {
    fn new(result: u8, carry: u8, half: u8, subtracted: bool) -> Self {
        Self {
            result,
            carry,
            half,
            subtracted,
        }
    }

    #[inline(always)]
    pub fn is_zero(self) -> bool {
        self.result == 0
    }

    #[inline]
    pub fn to_byte(self) -> u8 {
        let flag = |on: bool, bit: u8| if on { bit } else { 0 };
        flag(self.result == 0, ZERO)
            | flag(self.subtracted, SUBTRACT)
            | flag(self.half & 0x10 != 0, HALF_CARRY)
            | flag(self.carry != 0, CARRY)
    }

    #[inline]
    pub fn from_byte(flags: u8) -> Self {
        Self::new(
            u8::from(flags & ZERO == 0),
            flags >> 4 & 1,
            flags >> 1 & 0x10,
            flags & SUBTRACT != 0,
        )
    }

    #[inline(always)]
    pub fn add(a: u8, value: u8, carry: u8) -> Self {
        let sum = u16::from(a) + u16::from(value) + u16::from(carry);
        Self::new(sum as u8, (sum >> 8) as u8, a ^ value ^ sum as u8, false)
    }

    #[inline(always)]
    pub fn subtract(a: u8, value: u8, carry: u8) -> Self {
        let rest = u16::from(a)
            .wrapping_sub(value.into())
            .wrapping_sub(carry.into());
        let carry = (rest >> 8) as u8 & 1;
        Self::new(rest as u8, carry, a ^ value ^ rest as u8, true)
    }

    /// AND sets the half carry (`half` = 0x10), OR and XOR do not.
    #[inline(always)]
    pub fn logic(result: u8, half: u8) -> Self {
        Self::new(result, 0, half, false)
    }

    #[inline(always)]
    pub fn increment(self, value: u8) -> Self {
        let result = value.wrapping_add(1);
        Self::new(result, self.carry, value ^ 1 ^ result, false)
    }

    #[inline(always)]
    pub fn decrement(self, value: u8) -> Self {
        let result = value.wrapping_sub(1);
        Self::new(result, self.carry, value ^ 1 ^ result, true)
    }

    #[inline(always)]
    pub fn add_words(self, hl: u16, value: u16) -> (Self, u16) {
        let sum = u32::from(hl) + u32::from(value);
        let half = ((u32::from(hl ^ value) ^ sum) >> 8) as u8;
        let flags = Self::new(self.result, (sum >> 16) as u8, half, false);
        (flags, sum as u16)
    }

    #[inline]
    pub fn add_to_sp(sp: u16, offset: u8) -> (Self, u16) {
        let low = sp as u8;
        let sum = u16::from(low) + u16::from(offset);
        let flags = Self::new(1, (sum >> 8) as u8, low ^ offset ^ sum as u8, false);
        (flags, sp.wrapping_add_signed(i16::from(offset as i8)))
    }

    /// RLCA and RLA (`right` = 0), RRCA and RRA (1), with the bit that comes in.
    #[inline(always)]
    pub fn rotate_a(a: u8, bit: u8, right: u8) -> (Self, u8) {
        let (result, carry) = if right != 0 {
            (a >> 1 | bit << 7, a & 1)
        } else {
            (a << 1 | bit, a >> 7)
        };
        (Self::new(1, carry, 0, false), result)
    }

    pub fn with_carry(self, carry: u8) -> Self {
        Self::new(self.result, carry, 0, false)
    }

    pub fn complemented(self) -> Self {
        Self::new(self.result, self.carry, 0x10, true)
    }

    /// DAA. The new value of A is the result.
    #[inline]
    pub fn decimal_adjust(self, a: u8) -> Self {
        let mut correction = 0;
        if self.half & 0x10 != 0 || (!self.subtracted && a & 0xF > 9) {
            correction |= 0x06;
        }
        let carry = self.carry != 0 || (!self.subtracted && a > 0x99);
        if carry {
            correction |= 0x60;
        }
        let result = if self.subtracted {
            a.wrapping_sub(correction)
        } else {
            a.wrapping_add(correction)
        };
        Self::new(result, carry.into(), 0, self.subtracted)
    }

    /// The instructions behind the 0xCB prefix, on a value from anywhere.
    #[inline(always)]
    pub fn prefixed(self, opcode: u8, value: u8) -> (Self, u8) {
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
            8..16 => return (Self::new(value & bit, self.carry, 0x10, false), value),
            16..24 => return (self, value & !bit),
            _ => return (self, value | bit),
        };
        (Self::new(result, carry, 0, false), result)
    }
}
