//! Numbers of the floating-point unit.

/// To single precision and back, as every single-precision operation ends.
pub fn single(value: f64) -> f64 {
    f64::from(value as f32)
}

/// The bits of a register as `stfs` writes them: a number that has no normal single form
/// becomes a denormal by shifting, without rounding.
pub fn store_single(value: f64) -> u32 {
    let bits = value.to_bits();
    let exponent = (bits >> 52 & 0x7FF) as u32;
    let sign = (bits >> 32) as u32 & 0x8000_0000;
    if exponent > 896 || bits & 0x7FFF_FFFF_FFFF_FFFF == 0 {
        return (bits >> 32) as u32 & 0xC000_0000 | (bits >> 29) as u32 & 0x3FFF_FFFF;
    }
    if exponent < 874 {
        return sign;
    }
    let fraction = (0x80_0000 | (bits >> 29) as u32 & 0x7F_FFFF) >> (897 - exponent);
    sign | fraction
}

/// `fctiw` and `fctiwz`: the rounded integer, held to the range.
pub fn to_integer(value: f64, rounding: u32) -> u32 {
    if value.is_nan() {
        return 0x8000_0000;
    }
    let rounded = match rounding & 3 {
        0 => value.round_ties_even(),
        1 => value.trunc(),
        2 => value.ceil(),
        _ => value.floor(),
    };
    rounded as i32 as u32
}

/// The arithmetic of doubles, see `settled`.
pub fn add(a: f64, b: f64) -> f64 {
    settled(a + b, [a, b])
}

pub fn subtract(a: f64, b: f64) -> f64 {
    settled(a - b, [a, b])
}

pub fn multiply(a: f64, b: f64) -> f64 {
    settled(a * b, [a, b])
}

pub fn divide(a: f64, b: f64) -> f64 {
    settled(a / b, [a, b])
}

/// One divided by the square root, as `frsqrte` estimates it.
pub fn inverse_root(b: f64) -> f64 {
    settled(1.0 / b.sqrt(), [b])
}

/// `fmadd` and its kin: one rounding.
pub fn multiply_add(a: f64, c: f64, b: f64) -> f64 {
    settled(a.mul_add(c, b), [b, a, c])
}

/// `fnmadd` and its kin: the sign turns after rounding. Kept apart for the compiler, which
/// otherwise makes one instruction of both that gives +0 where the console gives -0.
pub fn negative_multiply_add(a: f64, c: f64, b: f64) -> f64 {
    -std::hint::black_box(multiply_add(a, c, b))
}

/// The result of a calculation with some operands: as the processor gives it on ARM.
#[cfg(target_arch = "aarch64")]
#[inline(always)]
fn settled<const N: usize>(result: f64, _operands: [f64; N]) -> f64 {
    result
}

/// The result of a calculation with some operands. What is no number has many forms, and
/// processors of the x86 family choose others than ARM's; a browser may run on either. Saved states are to go on the
/// same everywhere, so here is ARM's rule. Translated code leaves these cases to this.
#[cfg(not(target_arch = "aarch64"))]
#[inline(always)]
fn settled<const N: usize>(result: f64, operands: [f64; N]) -> f64 {
    if result.is_nan() {
        no_number(&operands)
    } else {
        result
    }
}

/// A signalling operand goes before a quiet one, then the first; without any, there is one
/// form for all. A quiet first summand gives way to infinity times 0.
#[cfg(not(target_arch = "aarch64"))]
#[cold]
fn no_number(operands: &[f64]) -> f64 {
    const QUIET: u64 = 1 << 51;
    const OWN: f64 = f64::from_bits(0x7FF8_0000_0000_0000);
    let quiet = |value: f64| value.to_bits() & QUIET != 0;
    let mut found = operands.iter().copied().filter(|value| value.is_nan());
    if let Some(loud) = found.clone().find(|value| !quiet(*value)) {
        return f64::from_bits(loud.to_bits() | QUIET);
    }
    if let [_, a, c] = *operands {
        if a.is_infinite() && c == 0.0 || a == 0.0 && c.is_infinite() {
            return OWN;
        }
    }
    found.next().unwrap_or(OWN)
}

/// What kind of number a result is, as the five bits of the status register that say so.
pub fn class(value: f64, single: bool) -> u32 {
    use std::num::FpCategory::{Infinite, Nan, Normal, Subnormal, Zero};
    let kind = if single {
        (value as f32).classify()
    } else {
        value.classify()
    };
    let bits = match (kind, value.is_sign_negative()) {
        (Nan, _) => 0b10001,
        (Infinite, true) => 0b01001,
        (Normal, true) => 0b01000,
        (Subnormal, true) => 0b11000,
        (Zero, true) => 0b10010,
        (Zero, false) => 0b00010,
        (Subnormal, false) => 0b10100,
        (Normal, false) => 0b00100,
        (Infinite, false) => 0b00101,
    };
    bits << 12
}

/// The register that an instruction's result goes to when that sets the status bits of
/// `class`, and whether the result is single.
pub fn result_of(code: u32) -> Option<(usize, bool)> {
    let low = code >> 1 & 31;
    let sets = match code >> 26 {
        59 => true,
        63 => matches!(low, 18 | 20 | 21 | 25 | 26 | 28..=31) || code >> 1 & 0x3FF == 12,
        4 => matches!(low, 10..=15 | 18 | 20 | 21 | 24..=26 | 28..=31),
        _ => false,
    };
    let single = code >> 26 != 63 || low == 12;
    sets.then_some(((code >> 21 & 31) as usize, single))
}

#[cfg(test)]
mod tests {
    use crate::console::Console;

    #[test]
    fn programs_see_what_kind_the_last_result_is() {
        // The four bits of `mcrfs` for the status bits 12 to 15 and 16 to 19.
        for (value, high, low) in [
            (1.0, 0, 0b0100),
            (-1.0, 0, 0b1000),
            (0.0, 0, 0b0010),
            (-0.0, 1, 0b0010),
            (f64::INFINITY, 0, 0b0101),
            (f64::NEG_INFINITY, 0, 0b1001),
            (f64::NAN, 1, 0b0001),
            // A normal number of double precision, but not of single.
            (1e-40, 1, 0b0100),
        ] {
            let mut console = Console::new();
            console.write32(0x1000, 0xFC40_0818); // frsp f2, f1
            console.write32(0x1004, 0xFC90_0080); // mcrfs cr1, 4
            console.write32(0x1008, 0xFC0C_0080); // mcrfs cr0, 3
            console.cpu.msr |= 0x2000;
            console.cpu.pc = 0x1000;
            console.cpu.ps[1][0] = value;
            for _ in 0..3 {
                let code = console.read32(console.cpu.pc);
                console.execute(code);
            }
            assert_eq!(
                (console.cpu.cr[0], console.cpu.cr[1]),
                (high, low),
                "{value}"
            );
        }
    }
}
