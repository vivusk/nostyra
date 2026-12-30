//! The arithmetic of the floating-point unit and of the vector units.
//!
//! The console knows neither infinity nor "no number" nor denormals, and it cuts results
//! off instead of rounding them. The rules here are the ones every translator follows with
//! the processor's own instructions, so all of them give the same bits:
//!
//! - an operand with the highest exponent counts as the largest number of its sign, and
//!   one with the lowest exponent as zero of its sign (`operand`);
//! - the exact result is cut off towards zero; what is too large becomes the largest
//!   number, what is too small becomes zero of its sign.
//!
//! ARM and x86 do this by themselves once their rounding is set to "towards zero" and
//! denormals are off. Here, and in WebAssembly, which has no such setting, the result is
//! calculated with twice the precision and then cut.

pub mod four;
mod single;

/// The largest number, without its sign.
pub const LARGEST: u32 = 0x7F7F_FFFF;
const SIGN: u32 = 0x8000_0000;
const EXPONENT: u32 = 0x7F80_0000;

/// The smallest number, and the largest, with twice the precision.
const SMALLEST_WIDE: f64 = f32::MIN_POSITIVE as f64;
const LARGEST_WIDE: f64 = f32::MAX as f64;
/// The bits that only a number of twice the precision has.
const MORE: u64 = 0x1FFF_FFFF;

/// What an operand counts as.
#[inline(always)]
pub fn operand(bits: u32) -> u32 {
    let exponent = bits & EXPONENT;
    let sign = bits & SIGN;
    let small = if exponent == 0 { sign } else { bits };
    if exponent == EXPONENT {
        sign | LARGEST
    } else {
        small
    }
}

#[inline(always)]
fn wide(bits: u32) -> f64 {
    f64::from(f32::from_bits(operand(bits)))
}

/// Cuts a number off to single precision.
#[inline(always)]
fn cut(value: f64) -> u32 {
    let value = f64::from_bits(value.to_bits() & !MORE);
    let size = value.abs();
    // Exact if it is in the range.
    let bits = (value as f32).to_bits();
    let sign = bits & SIGN;
    let small = if size < SMALLEST_WIDE { sign } else { bits };
    if size > LARGEST_WIDE {
        sign | LARGEST
    } else {
        small
    }
}

#[inline(always)]
pub fn add(a: u32, b: u32) -> u32 {
    let (a, b) = (wide(a), wide(b));
    let sum = a + b;
    // What the sum in double precision lost.
    let part = sum - a;
    let lost = (a - (sum - part)) + (b - part);
    // The exact sum is then a little nearer to zero than `sum`.
    let nearer = (lost != 0.0) & ((lost < 0.0) != (sum < 0.0));
    cut(f64::from_bits(sum.to_bits() - u64::from(nearer)))
}

#[inline(always)]
pub fn subtract(a: u32, b: u32) -> u32 {
    add(a, b ^ SIGN)
}

#[inline(always)]
pub fn multiply(a: u32, b: u32) -> u32 {
    cut(wide(a) * wide(b))
}

/// `a / b`. The caller has seen to a divisor of zero.
#[inline(always)]
pub fn divide(a: u32, b: u32) -> u32 {
    cut(wide(a) / wide(b))
}

/// The square root of the number without its sign.
#[inline(always)]
pub fn root(a: u32) -> u32 {
    cut(wide(a & !SIGN).sqrt())
}

/// The key by which numbers compare: their bits, with negative ones turned around.
#[inline(always)]
fn order(bits: u32) -> i32 {
    bits as i32 ^ ((bits as i32 >> 31) as u32 >> 1) as i32
}

/// The key by which values compare: both zeros and everything tiny are one, and so is
/// everything with the highest exponent.
#[inline(always)]
pub fn order_of_value(bits: u32) -> i32 {
    let value = operand(bits);
    if value & !SIGN == 0 {
        0
    } else {
        order(value)
    }
}

/// The larger one, by bits alone: nothing is held to a range.
#[inline(always)]
pub fn larger(a: u32, b: u32) -> u32 {
    if order(a) > order(b) {
        a
    } else {
        b
    }
}

#[inline(always)]
pub fn smaller(a: u32, b: u32) -> u32 {
    if order(a) < order(b) {
        a
    } else {
        b
    }
}

/// A number times a power of two as an integer, cut off and held to the range.
#[inline(always)]
pub fn to_integer(bits: u32, shift: u32) -> u32 {
    let value = wide(bits) * f64::from(1u32 << shift);
    value as i32 as u32
}

/// An integer divided by a power of two, cut off to a number.
#[inline(always)]
pub fn from_integer(value: u32, shift: u32) -> u32 {
    cut(f64::from(value as i32) / f64::from(1u32 << shift))
}

#[cfg(test)]
#[path = "float_tests.rs"]
mod tests;
