//! Floating-point arithmetic with the same bits on every computer.
//!
//! Only what IEEE 754 defines exactly is used: + - * / and square roots of f32 and f64.
//! What differs between computers is settled here: the bits of a NaN, and numbers so small
//! that they have fewer digits, which the SH-4 takes for zero. Rust never joins a
//! multiplication and an addition by itself.
//!
//! The Dreamcast rounds towards zero unless a program changes that. Computers cannot be told
//! to from safe Rust, so [`cut`] does it by hand from the next larger format.
//!
//! Not there: the flags for causes and exceptions in FPSCR, and rounding towards zero with 64
//! bits (results are the nearest ones).

use crate::cpu::fpscr;

pub const NAN: u32 = 0x7FBF_FFFF;
const NAN64: u64 = 0x7FF7_FFFF_FFFF_FFFF;
const SIGN: u32 = 1 << 31;
/// The bits of an f64 that an f32 does not have.
const BELOW: u64 = (1 << 29) - 1;

/// A register as a number.
#[inline(always)]
pub fn number(bits: u32) -> f32 {
    f32::from_bits(if bits & 0x7F80_0000 == 0 {
        bits & SIGN
    } else {
        bits
    })
}

/// A number as a register.
#[inline(always)]
pub fn register(value: f32) -> u32 {
    let bits = value.to_bits();
    if (bits & !SIGN).wrapping_sub(0x0080_0000) < 0x7F00_0000 {
        bits
    } else {
        unusual(bits)
    }
}

#[inline(never)]
fn unusual(bits: u32) -> u32 {
    if bits & 0x7F80_0000 == 0 {
        bits & SIGN
    } else if bits & 0x007F_FFFF != 0 {
        NAN
    } else {
        bits
    }
}

/// Rounds towards zero. `exact` says that `value` is infinite or not a number because it
/// really is.
#[inline(always)]
fn cut(value: f64) -> u32 {
    let bits = value.to_bits();
    let sign = (bits >> 32) as u32 & SIGN;
    let exponent = (bits >> 52 & 0x7FF) as i32 - 1023 + 127;
    if (1..255).contains(&exponent) {
        return sign | (exponent as u32) << 23 | (bits >> 29) as u32 & 0x007F_FFFF;
    }
    if exponent <= 0 {
        sign
    } else if value.is_nan() {
        NAN
    } else if value.is_infinite() {
        sign | 0x7F80_0000
    } else {
        sign | 0x7F7F_FFFF
    }
}

/// `x + y` with enough digits that rounding the sum again is right. The plain sum can end up
/// on a border between two f32 although the true one lies beside it.
#[inline(always)]
fn sum(x: f64, y: f64, border: u64) -> f64 {
    let sum = x + y;
    let is_inexact = sum - x != y || sum - y != x;
    if sum.to_bits() & BELOW == border && is_inexact {
        beside(x, y, sum)
    } else {
        sum
    }
}

#[inline(never)]
fn beside(x: f64, y: f64, sum: f64) -> f64 {
    if !sum.is_finite() || sum == 0.0 {
        return sum;
    }
    // What was lost, exactly.
    let y_in = sum - x;
    let lost = (x - (sum - y_in)) + (y - y_in);
    let bits = sum.to_bits();
    if lost == 0.0 {
        sum
    } else if (lost > 0.0) == (sum > 0.0) {
        f64::from_bits(bits + 1)
    } else {
        f64::from_bits(bits - 1)
    }
}

const HALF_WAY: u64 = 1 << 28;

#[inline(always)]
pub fn add(a: u32, b: u32, mode: u32) -> u32 {
    let (a, b) = (number(a), number(b));
    if mode & fpscr::TO_ZERO == 0 {
        register(a + b)
    } else {
        cut(sum(a.into(), b.into(), 0))
    }
}

#[inline(always)]
pub fn sub(a: u32, b: u32, mode: u32) -> u32 {
    let (a, b) = (number(a), number(b));
    if mode & fpscr::TO_ZERO == 0 {
        register(a - b)
    } else {
        cut(sum(a.into(), -f64::from(b), 0))
    }
}

#[inline(always)]
pub fn mul(a: u32, b: u32, mode: u32) -> u32 {
    let (a, b) = (number(a), number(b));
    if mode & fpscr::TO_ZERO == 0 {
        register(a * b)
    } else {
        cut(f64::from(a) * f64::from(b))
    }
}

#[inline(always)]
pub fn div(a: u32, b: u32, mode: u32) -> u32 {
    let (a, b) = (number(a), number(b));
    if mode & fpscr::TO_ZERO == 0 {
        register(a / b)
    } else {
        cut(f64::from(a) / f64::from(b))
    }
}

/// `a * b + c`, rounded once.
#[inline(always)]
pub fn mul_add(a: u32, b: u32, c: u32, mode: u32) -> u32 {
    let product = f64::from(number(a)) * f64::from(number(b));
    let c = f64::from(number(c));
    if mode & fpscr::TO_ZERO == 0 {
        register(sum(product, c, HALF_WAY) as f32)
    } else {
        cut(sum(product, c, 0))
    }
}

pub fn sqrt(a: u32, mode: u32) -> u32 {
    let a = number(a);
    if mode & fpscr::TO_ZERO == 0 {
        register(a.sqrt())
    } else {
        cut(f64::from(a).sqrt())
    }
}

/// One divided by the square root. The hardware is off by up to the last bit but one.
pub fn inverse_sqrt(a: u32) -> u32 {
    register((1.0 / f64::from(number(a)).sqrt()) as f32)
}

pub fn from_integer(value: u32, mode: u32) -> u32 {
    let value = value as i32;
    if mode & fpscr::TO_ZERO == 0 {
        register(value as f32)
    } else {
        cut(value.into())
    }
}

pub fn to_integer(a: u32) -> u32 {
    integer(number(a).into())
}

fn integer(value: f64) -> u32 {
    if value.is_nan() {
        1 << 31
    } else {
        value as i32 as u32
    }
}

#[inline(always)]
pub fn equal(a: u32, b: u32) -> bool {
    number(a) == number(b)
}

#[inline(always)]
pub fn greater(a: u32, b: u32) -> bool {
    number(a) > number(b)
}

/// The sum of four products. The hardware rounds in a way of its own, to about as many digits.
#[inline(always)]
pub fn inner_product(a: &[u32; 4], b: &[u32; 4]) -> u32 {
    let mut products = [0.0; 4];
    for (product, (a, b)) in products.iter_mut().zip(a.iter().zip(b)) {
        *product = number(*a) * number(*b);
    }
    let [x, y, z, w] = products;
    register((x + y) + (z + w))
}

/// A matrix, column by column, times a vector.
#[inline(always)]
pub fn transform(matrix: &[u32; 16], vector: &[u32; 4]) -> [u32; 4] {
    let mut result = [0.0; 4];
    for (column, value) in matrix.as_chunks::<4>().0.iter().zip(vector) {
        let value = number(*value);
        for (result, factor) in result.iter_mut().zip(column) {
            *result += f32::from_bits(*factor) * value;
        }
    }
    result.map(register)
}

/// Two registers as an f64.
fn number64([high, low]: [u32; 2]) -> f64 {
    let bits = u64::from(high) << 32 | u64::from(low);
    f64::from_bits(if bits >> 52 & 0x7FF == 0 {
        bits & 1 << 63
    } else {
        bits
    })
}

fn registers64(value: f64) -> [u32; 2] {
    let bits = if value.is_nan() {
        NAN64
    } else if value.is_subnormal() {
        value.to_bits() & 1 << 63
    } else {
        value.to_bits()
    };
    [(bits >> 32) as u32, bits as u32]
}

/// Calculations with 64 bits.
#[derive(Clone, Copy)]
pub enum Double {
    Add,
    Sub,
    Mul,
    Div,
    Sqrt,
}

/// For `Sqrt` only the first number counts.
pub fn calculate64(what: Double, a: [u32; 2], b: [u32; 2]) -> [u32; 2] {
    let (a, b) = (number64(a), number64(b));
    registers64(match what {
        Double::Add => a + b,
        Double::Sub => a - b,
        Double::Mul => a * b,
        Double::Div => a / b,
        Double::Sqrt => a.sqrt(),
    })
}

pub fn equal64(a: [u32; 2], b: [u32; 2]) -> bool {
    number64(a) == number64(b)
}

pub fn greater64(a: [u32; 2], b: [u32; 2]) -> bool {
    number64(a) > number64(b)
}

pub fn to_integer64(a: [u32; 2]) -> u32 {
    integer(number64(a))
}

pub fn from_integer64(value: u32) -> [u32; 2] {
    registers64((value as i32).into())
}

pub fn narrow(a: [u32; 2], mode: u32) -> u32 {
    let a = number64(a);
    if mode & fpscr::TO_ZERO == 0 {
        register(a as f32)
    } else {
        cut(a)
    }
}

pub fn widen(a: u32) -> [u32; 2] {
    registers64(number(a).into())
}

/// Sines of a quarter turn in 0x4000 steps. Calculated without the computer's own functions,
/// whose last bits differ.
pub struct Sines(Vec<u32>);

impl Sines {
    pub fn new() -> Self {
        Self(
            (0..=0x4000)
                .map(|i| (sine_in_quarter(i, 0x4000) as f32).to_bits())
                .collect(),
        )
    }

    fn sine(&self, angle: u32) -> u32 {
        let place = angle & 0x3FFF;
        let at = if angle & 0x4000 == 0 {
            place
        } else {
            0x4000 - place
        };
        let value = self.0.get(at as usize).copied().unwrap_or(0);
        if angle & 0x8000 != 0 && value != 0 {
            value | SIGN
        } else {
            value
        }
    }

    /// Sine and cosine of an angle; 0x10000 is a full turn.
    pub fn both(&self, angle: u32) -> [u32; 2] {
        [self.sine(angle), self.sine(angle.wrapping_add(0x4000))]
    }
}

/// The sine of an angle in a quarter turn that has so many steps.
pub fn sine_in_quarter(angle: u32, steps: u32) -> f64 {
    let step = std::f64::consts::FRAC_PI_2 / f64::from(steps);
    // From the nearer end, where the series is short.
    if angle <= steps / 2 {
        sine(f64::from(angle) * step)
    } else {
        cosine(f64::from(steps - angle) * step)
    }
}

/// Taylor series: far more digits than an f32 has, up to an eighth of a turn.
fn sine(x: f64) -> f64 {
    series(x, x, 1.0)
}

fn cosine(x: f64) -> f64 {
    series(1.0, x, 0.0)
}

fn series(first: f64, x: f64, mut n: f64) -> f64 {
    let (mut term, mut sum) = (first, first);
    for _ in 0..12 {
        term = -term * x * x / ((n + 1.0) * (n + 2.0));
        sum += term;
        n += 2.0;
    }
    sum
}

#[cfg(test)]
#[path = "fpu_tests.rs"]
mod tests;
