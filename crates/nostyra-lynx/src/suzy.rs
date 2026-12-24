//! Suzy's registers and her multiplier and divider. The sprite engine is in `sprite`.

use nostyra_core_kit::state_fields;

use crate::sprite::Engine;

/// Offsets of 16-bit registers in `Suzy::registers`; the high byte follows.
pub mod register {
    pub const TILT_SUM: usize = 0x02;
    pub const SCREEN_X: usize = 0x04;
    pub const SCREEN_Y: usize = 0x06;
    pub const VIDEO: usize = 0x08;
    pub const COLLISION: usize = 0x0A;
    pub const NEXT: usize = 0x10;
    pub const DATA: usize = 0x12;
    pub const X: usize = 0x14;
    pub const Y: usize = 0x16;
    pub const WIDTH: usize = 0x18;
    pub const HEIGHT: usize = 0x1A;
    pub const STRETCH: usize = 0x1C;
    pub const TILT: usize = 0x1E;
    pub const ROW: usize = 0x22;
    pub const DEPOSITORY: usize = 0x24;
    pub const HEIGHT_SUM: usize = 0x26;
    pub const WIDTH_OFFSET: usize = 0x28;
    pub const HEIGHT_OFFSET: usize = 0x2A;
    pub const BLOCK: usize = 0x2C;
}

/// The arithmetic unit works on the sprite engine's registers. These are the letters of the
/// manual: AB * CD = EFGH with the sum in JKLM, EFGH / NP = ABCD with the rest in LM.
const D: usize = 0x12;
const C: usize = 0x13;
const B: usize = 0x14;
const A: usize = 0x15;
const P: usize = 0x16;
const H: usize = 0x20;
const E: usize = 0x23;
const M: usize = 0x2C;

/// Bits of SPRSYS as written.
const SIGNED: u8 = 0x80;
const ACCUMULATE: u8 = 0x40;
pub const NO_COLLISIONS: u8 = 0x20;
pub const STRETCH_HEIGHT: u8 = 0x10;
const LEFT_HANDED: u8 = 0x08;
const CLEAR_UNSAFE: u8 = 0x04;
const STOP: u8 = 0x02;
/// And as read.
const MATH_BUSY: u8 = 0x80;
const MATH_WARNING: u8 = 0x40;
const LAST_CARRY: u8 = 0x20;
const UNSAFE: u8 = 0x04;

#[derive(Default)]
pub struct Suzy {
    pub registers: Registers,
    /// SPRSYS as last written.
    pub control: u8,
    /// The math unit is busy until then.
    pub math_done: i64,
    /// Overflow of the sum, or division by zero.
    warning: bool,
    carry: bool,
    unsafe_access: bool,
    /// What the signs of AB and CD were before they became positive.
    negative: [bool; 2],
    pub stop: bool,
    pub bus_enabled: bool,
    pub engine: Engine,
}

state_fields!(Suzy: registers, control, math_done, warning, carry, unsafe_access, negative, stop, bus_enabled, engine);

pub struct Registers {
    bytes: [u8; 0x40],
}

state_fields!(Registers: bytes);

impl Default for Registers {
    fn default() -> Self {
        Self { bytes: [0; 0x40] }
    }
}

impl Registers {
    pub fn word(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.bytes[at], self.bytes[at + 1]])
    }

    pub fn set_word(&mut self, at: usize, value: u16) {
        self.bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn long(&self, at: usize) -> u32 {
        u32::from(self.word(at)) | u32::from(self.word(at + 2)) << 16
    }

    fn set_long(&mut self, at: usize, value: u32) {
        self.set_word(at, value as u16);
        self.set_word(at + 2, (value >> 16) as u16);
    }
}

impl Suzy {
    /// Reads 0xFC00 to 0xFC7F. The math registers at 0x50 and 0x60 are the same cells as
    /// those of the sprite engine at 0x10 and 0x20.
    pub fn read_register(&self, address: u8) -> u8 {
        self.registers.bytes[usize::from(address & 0x3F)]
    }

    pub fn write_register(&mut self, address: u8, value: u8, clock: i64) {
        let at = usize::from(address & 0x3F);
        self.registers.bytes[at] = value;
        if at & 1 == 0 {
            self.registers.bytes[at + 1] = 0;
        }
        if address & 0x40 == 0 {
            return;
        }
        match at {
            C => self.negative[1] = self.make_positive(D),
            A => {
                self.negative[0] = self.make_positive(B);
                self.multiply(clock);
            }
            E => self.divide(clock),
            M => self.warning = false,
            _ => {}
        }
    }

    /// The multiplier only knows positive numbers. Returns whether it was a negative one, in
    /// the hardware's opinion: 0 is, 0x8000 is not.
    fn make_positive(&mut self, at: usize) -> bool {
        if self.control & SIGNED == 0 {
            return false;
        }
        let value = self.registers.word(at);
        let negative = value.wrapping_sub(1) & 0x8000 != 0;
        if negative {
            self.registers.set_word(at, value.wrapping_neg());
        }
        negative
    }

    fn multiply(&mut self, clock: i64) {
        let factors = [B, D].map(|at| u32::from(self.registers.word(at)));
        let mut product = factors[0] * factors[1];
        let signed = self.control & SIGNED != 0;
        self.carry = signed && self.negative[0] != self.negative[1];
        if self.carry {
            product = product.wrapping_neg();
        }
        self.registers.set_long(H, product);
        let accumulate = self.control & ACCUMULATE != 0;
        if accumulate {
            let (sum, carry) = self.registers.long(M).overflowing_add(product);
            self.registers.set_long(M, sum);
            self.carry = carry;
            self.warning |= carry && !signed;
        }
        self.unsafe_access = true;
        self.math_done = clock + if signed || accumulate { 54 } else { 44 };
    }

    fn divide(&mut self, clock: i64) {
        let divisor = self.registers.word(P);
        let dividend = self.registers.long(H);
        let (quotient, rest) = match dividend.checked_div(u32::from(divisor)) {
            Some(quotient) => (quotient, dividend % u32::from(divisor)),
            None => (u32::MAX, 0),
        };
        self.registers.set_long(D, quotient);
        self.registers.set_long(M, rest);
        self.warning = divisor == 0;
        self.carry = divisor == 0 || rest != 0;
        self.unsafe_access = true;
        self.math_done = clock + 176 + 14 * i64::from(divisor.leading_zeros());
    }

    pub fn status(&self, clock: i64) -> u8 {
        let flag = |set: bool, bit: u8| if set { bit } else { 0 };
        flag(clock < self.math_done, MATH_BUSY)
            | flag(self.warning, MATH_WARNING)
            | flag(self.carry, LAST_CARRY)
            | self.control & (STRETCH_HEIGHT | LEFT_HANDED)
            | flag(self.unsafe_access, UNSAFE)
            | flag(self.stop, STOP)
            | u8::from(self.engine.busy)
    }

    pub fn set_control(&mut self, value: u8) {
        self.control = value;
        self.stop = value & STOP != 0;
        if value & CLEAR_UNSAFE != 0 {
            self.unsafe_access = false;
        }
    }

    /// The cross turned around for left-handed players: up and down, left and right swap.
    pub fn joystick(&self, buttons: u8) -> u8 {
        if self.control & LEFT_HANDED == 0 {
            return buttons;
        }
        buttons & 0x0F | (buttons & 0xA0) >> 1 | (buttons & 0x50) << 1
    }
}
