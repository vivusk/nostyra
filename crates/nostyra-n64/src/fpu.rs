//! The FPU: registers, FCSR, and which way an operation is calculated.
//!
//! `soft_float` is right about every bit, but slow. The host calculates an operation if the
//! operands and the result are ordinary numbers and the rounding is the usual one: for that
//! IEEE 754 leaves no choice, so ARM, Intel and WebAssembly agree. NaN, denormal numbers,
//! overflow and the other roundings always take the slow way.
//!
//! Whether the last result was exact is worked out only when somebody looks.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::op::{double, single};
use crate::save_state::fields;
use crate::soft_float::{flag, Format, Outcome, Rounding, Settings, DOUBLE, SINGLE};

const CONDITION: u32 = 1 << 23;
const FLUSH: u32 = 1 << 24;
const WRITABLE: u32 = 0x0183_FFFF;
const CAUSE: u32 = 0x3F << 12;

/// An operation whose Cause bits are not known yet.
#[derive(Clone, Copy, Default)]
struct Last {
    opcode: u32,
    a: u64,
    b: u64,
}

pub struct Fpu {
    /// The registers in halves: register n is `2n` (lower) and `2n + 1` (upper).
    pub halves: [u32; 64],
    control: u32,
    /// The host may calculate: usual rounding, and Flags.I is set already.
    quick: bool,
    last: Option<Last>,
}

impl StateItem for Fpu {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        self.settle();
        fields!(codec, self, halves, control);
        if codec.is_loading() {
            self.look_at_control();
        }
    }
}

/// The FPU cannot go on; the CPU has to raise an exception.
pub struct Trap;

#[inline(always)]
fn is_ordinary32(bits: u32) -> bool {
    // A normal number, but not the smallest: that may be a rounded-up smaller one.
    (bits << 1).wrapping_sub(0x0100_0001) < 0xFDFF_FFFF || bits << 1 == 0
}

#[inline(always)]
fn is_ordinary64(bits: u64) -> bool {
    (bits << 1).wrapping_sub(0x0020_0000_0000_0001) < 0xFFBF_FFFF_FFFF_FFFF || bits << 1 == 0
}

/// What the four quick operations are, by the lower bits of the opcode.
const ADD: u32 = 0;
const SUB: u32 = 1;
const MUL: u32 = 2;

macro_rules! quick_operation {
    ($name:ident, $any:ident, $float:ty, $read:ident, $write:ident, $ordinary:ident) => {
        /// Adds, subtracts, multiplies or divides (`OP` 0 to 3), if the host may do that.
        #[inline(always)]
        pub fn $name<const OP: u32>(&mut self, a: u8, b: u8, c: u8, opcode: u32) -> bool {
            let (x, y) = (self.$read(a), self.$read(b));
            if self.quick && $ordinary(x) && $ordinary(y) {
                let (p, q) = (<$float>::from_bits(x), <$float>::from_bits(y));
                let result = match OP {
                    ADD => p + q,
                    SUB => p - q,
                    MUL => p * q,
                    _ => p / q,
                }
                .to_bits();
                // Zero from a product may be a number that was too small.
                let is_true_zero = OP <= SUB || x << 1 == 0 || OP == MUL && y << 1 == 0;
                if $ordinary(result) && (result << 1 != 0 || is_true_zero) {
                    self.$write(c, result);
                    self.last = Some(Last {
                        opcode,
                        a: x.into(),
                        b: y.into(),
                    });
                    return true;
                }
            }
            false
        }

        #[inline(always)]
        pub fn $any<const OP: u32>(
            &mut self,
            a: u8,
            b: u8,
            c: u8,
            opcode: u32,
        ) -> Result<(), Trap> {
            if self.$name::<OP>(a, b, c, opcode) {
                return Ok(());
            }
            self.slowly(opcode, self.$read(a).into(), self.$read(b).into(), c)
        }
    };
}

impl Fpu {
    pub fn new() -> Self {
        Self {
            halves: [0; 64],
            control: 0,
            quick: false,
            last: None,
        }
    }

    #[inline(always)]
    pub fn read32(&self, half: u8) -> u32 {
        self.halves[usize::from(half & 63)]
    }

    #[inline(always)]
    pub fn write32(&mut self, half: u8, value: u32) {
        self.halves[usize::from(half & 63)] = value;
    }

    #[inline(always)]
    pub fn read64(&self, half: u8) -> u64 {
        let at = usize::from(half & 62);
        u64::from(self.halves[at]) | u64::from(self.halves[at | 1]) << 32
    }

    #[inline(always)]
    pub fn write64(&mut self, half: u8, value: u64) {
        let at = usize::from(half & 62);
        self.halves[at] = value as u32;
        self.halves[at | 1] = (value >> 32) as u32;
    }

    quick_operation!(quick32, any32, f32, read32, write32, is_ordinary32);
    quick_operation!(quick64, any64, f64, read64, write64, is_ordinary64);

    #[inline(always)]
    pub fn condition(&self) -> bool {
        self.control & CONDITION != 0
    }

    pub fn control(&mut self) -> u32 {
        self.settle();
        self.control
    }

    /// Works out the Cause bits of the last quick operation.
    fn settle(&mut self) {
        if let Some(Last { opcode, a, b }) = self.last.take() {
            let flags = match self.arithmetic(opcode, a, b) {
                Ok((_, flags)) | Err(flags) => flags,
            };
            self.control = self.control & !CAUSE | flags << 12;
        }
    }

    pub fn set_control(&mut self, value: u32) -> Result<(), Trap> {
        self.last = None;
        self.control = value & WRITABLE;
        self.look_at_control();
        let cause = self.control >> 12 & 0x3F;
        if cause & (self.control >> 7 & 0x1F | flag::UNIMPLEMENTED) != 0 {
            return Err(Trap);
        }
        Ok(())
    }

    /// Call when `control` was changed from outside.
    pub fn look_at_control(&mut self) {
        self.quick = self.control & 3 == 0
            && self.control >> 2 & flag::INEXACT != 0
            && self.control >> 7 & flag::INEXACT == 0;
    }

    /// Any operation, with 32 full registers. The CPU has decoded it already; this is for
    /// `fpu_check`.
    pub fn execute(&mut self, opcode: u32) -> Result<(), Trap> {
        let half = |shift: u32| (opcode >> shift & 31) as u8 * 2;
        let (a, b, c) = (half(11), half(16), half(6));
        match (opcode >> 21 & 31, opcode & 0x3F) {
            (16, 0) => self.any32::<0>(a, b, c, opcode),
            (16, 1) => self.any32::<1>(a, b, c, opcode),
            (16, 2) => self.any32::<2>(a, b, c, opcode),
            (16, 3) => self.any32::<3>(a, b, c, opcode),
            (17, 0) => self.any64::<0>(a, b, c, opcode),
            (17, 1) => self.any64::<1>(a, b, c, opcode),
            (17, 2) => self.any64::<2>(a, b, c, opcode),
            (17, 3) => self.any64::<3>(a, b, c, opcode),
            _ => self.other(opcode, true),
        }
    }

    /// Never lets the host calculate, until `control` changes.
    pub fn always_exact(&mut self) {
        self.quick = false;
    }

    fn settings(&self) -> Settings {
        Settings {
            rounding: Rounding::from_bits(self.control),
            // With these exceptions switched on the program wants to know.
            flush: self.control & FLUSH != 0
                && self.control >> 7 & (flag::UNDERFLOW | flag::INEXACT) == 0,
        }
    }

    fn arithmetic(&self, opcode: u32, a: u64, b: u64) -> Outcome {
        let format = format_of(opcode);
        let settings = self.settings();
        match opcode & 0x3F {
            0 => format.add(a, b, settings),
            1 => format.subtract(a, b, settings),
            2 => format.multiply(a, b, settings),
            3 => format.divide(a, b, settings),
            _ => format.square_root(a, settings),
        }
    }

    #[inline(never)]
    fn slowly(&mut self, opcode: u32, a: u64, b: u64, to: u8) -> Result<(), Trap> {
        let outcome = self.arithmetic(opcode, a, b);
        let value = self.finish(outcome)?;
        if format_of(opcode) == DOUBLE {
            self.write64(to, value);
        } else {
            self.write32(to, value as u32);
        }
        Ok(())
    }

    /// Sets Cause and Flags. The result is only valid without an exception.
    fn finish(&mut self, outcome: Outcome) -> Result<u64, Trap> {
        self.last = None;
        let (value, flags) = match outcome {
            Ok((value, flags)) => (value, flags),
            Err(flags) => (0, flags),
        };
        self.control = self.control & !CAUSE | flags << 12;
        if flags & (self.control >> 7 & 0x1F | flag::UNIMPLEMENTED) != 0 {
            return Err(Trap);
        }
        self.control |= flags << 2;
        self.look_at_control();
        Ok(value)
    }

    /// The operations without a kind of their own. `full`: 32 full registers.
    #[inline(never)]
    pub fn other(&mut self, opcode: u32, full: bool) -> Result<(), Trap> {
        let half = |n: u32, wide: bool| {
            let n = n as u8;
            if wide {
                double(n, full)
            } else {
                single(n, full)
            }
        };
        let (ft, fs, fd) = (opcode >> 16 & 31, opcode >> 11 & 31, opcode >> 6 & 31);
        let wide_input = matches!(opcode >> 21 & 31, 17 | 21);
        let input = |fpu: &Self, n| {
            if wide_input {
                fpu.read64(half(n, true))
            } else {
                fpu.read32(half(n, false)).into()
            }
        };
        let a = input(self, fs);
        let settings = self.settings();
        let is_whole = opcode >> 21 & 31 >= 20;
        let format = format_of(opcode);
        let funct = opcode & 0x3F;

        let (outcome, wide) = if is_whole {
            let value = if wide_input {
                a as i64
            } else {
                a as i32 as i64
            };
            let to = match funct {
                0x20 => SINGLE,
                0x21 => DOUBLE,
                _ => return self.finish(Err(flag::UNIMPLEMENTED)).map(drop),
            };
            // Larger ones are left to software.
            let outcome = if value.unsigned_abs() >= 1 << 55 {
                Err(flag::UNIMPLEMENTED)
            } else {
                to.from_whole(value, settings)
            };
            (outcome, to == DOUBLE)
        } else {
            match funct {
                4 => (format.square_root(a, settings), format == DOUBLE),
                5 => (format.with_sign(a, true), format == DOUBLE),
                7 => (format.with_sign(a, false), format == DOUBLE),
                8..=15 => {
                    let bits = if funct < 12 { 64 } else { 32 };
                    let rounding = Rounding::from_bits(funct & 3);
                    (format.to_whole(a, bits, rounding), bits == 64)
                }
                0x20 if format == DOUBLE => (format.convert(a, SINGLE, settings), false),
                0x21 if format == SINGLE => (format.convert(a, DOUBLE, settings), true),
                0x24 => (format.to_whole(a, 32, settings.rounding), false),
                0x25 => (format.to_whole(a, 64, settings.rounding), true),
                0x30.. => {
                    let b = input(self, ft);
                    let (holds, flags) = format.compare(a, b, funct);
                    self.finish(Ok((0, flags)))?;
                    self.control = self.control & !CONDITION | if holds { CONDITION } else { 0 };
                    return Ok(());
                }
                _ => (Err(flag::UNIMPLEMENTED), false),
            }
        };
        let value = self.finish(outcome)?;
        if wide {
            self.write64(half(fd, true), value);
        } else {
            self.write32(half(fd, false), value as u32);
        }
        Ok(())
    }
}

fn format_of(opcode: u32) -> Format {
    if opcode >> 21 & 31 == 17 {
        DOUBLE
    } else {
        SINGLE
    }
}
