//! Sines, logarithms and the like, with the same bits on every computer.
//!
//! The functions of a computer's own library differ in their last bits, so these are sums of
//! products of f64, which IEEE 754 defines exactly. They have a few more digits than an f32.

use std::f64::consts::{FRAC_PI_2, LN_2, LOG2_E};

/// `c[0] + x * (c[1] + x * ...)`.
#[inline(always)]
fn polynomial<const N: usize>(x: f64, c: [f64; N]) -> f64 {
    let mut sum = 0.0;
    for factor in c.into_iter().rev() {
        sum = sum * x + factor;
    }
    sum
}

/// 1 / n!, with a sign that changes every second step.
const fn alternating<const N: usize>(first: u32) -> [f64; N] {
    let mut c = [0.0; N];
    let mut value = 1.0;
    let (mut i, mut n) = (0, first);
    while i < N {
        c[i] = value;
        value = -value / ((n + 1) as f64 * (n + 2) as f64);
        n += 2;
        i += 1;
    }
    c
}

const SINE: [f64; 8] = alternating(1);
const COSINE: [f64; 8] = alternating(0);

/// The sine of an angle from 0 to 1, where 1 is a quarter turn.
fn sine_in_quarter(x: f64) -> f64 {
    // From the nearer end, where the series is short.
    if x <= 0.5 {
        let x = x * FRAC_PI_2;
        x * polynomial(x * x, SINE)
    } else {
        let x = (1.0 - x) * FRAC_PI_2;
        polynomial(x * x, COSINE)
    }
}

/// The sine of an angle in quarter turns.
pub fn sine(x: f32) -> f32 {
    let x = f64::from(x);
    if !x.is_finite() {
        return f32::NAN;
    }
    // Exact: numbers too large for that are whole turns.
    let x = x - 4.0 * (x * 0.25).floor();
    let value = match x {
        x if x < 1.0 => sine_in_quarter(x),
        x if x < 2.0 => sine_in_quarter(2.0 - x),
        x if x < 3.0 => -sine_in_quarter(x - 2.0),
        x => -sine_in_quarter(4.0 - x),
    };
    value as f32
}

pub fn cosine(x: f32) -> f32 {
    let x = f64::from(x);
    if !x.is_finite() {
        return f32::NAN;
    }
    let x = x - 4.0 * (x * 0.25).floor();
    let value = match x {
        x if x < 1.0 => sine_in_quarter(1.0 - x),
        x if x < 2.0 => -sine_in_quarter(x - 1.0),
        x if x < 3.0 => -sine_in_quarter(3.0 - x),
        x => sine_in_quarter(x - 3.0),
    };
    value as f32
}

const fn exponential<const N: usize>() -> [f64; N] {
    let mut c = [0.0; N];
    let mut value = 1.0;
    let mut i = 0;
    while i < N {
        c[i] = value;
        value /= (i + 1) as f64;
        i += 1;
    }
    c
}

const EXPONENTIAL: [f64; 12] = exponential();

fn power_of_2(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x >= 1000.0 {
        return f64::INFINITY;
    }
    if x <= -1000.0 {
        return 0.0;
    }
    let whole = (x + 0.5).floor();
    let part = polynomial((x - whole) * LN_2, EXPONENTIAL);
    part * f64::from_bits(((1023 + whole as i64) as u64) << 52)
}

/// 2 to the power of `x`.
pub fn exp2(x: f32) -> f32 {
    power_of_2(x.into()) as f32
}

/// 1 / (2n + 1).
const fn odd_parts<const N: usize>() -> [f64; N] {
    let mut c = [0.0; N];
    let mut i = 0;
    while i < N {
        c[i] = 1.0 / (2 * i + 1) as f64;
        i += 1;
    }
    c
}

const ODD_PARTS: [f64; 12] = odd_parts();

fn logarithm(x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_infinite() {
        return x;
    }
    // Every f32 is a normal f64.
    let bits = x.to_bits();
    let mut exponent = (bits >> 52) as i64 - 1023;
    let mut part = f64::from_bits(bits & ((1 << 52) - 1) | 1023 << 52);
    if part > std::f64::consts::SQRT_2 {
        part *= 0.5;
        exponent += 1;
    }
    let y = (part - 1.0) / (part + 1.0);
    exponent as f64 + 2.0 * LOG2_E * y * polynomial(y * y, ODD_PARTS)
}

/// The logarithm to base 2.
pub fn log2(x: f32) -> f32 {
    logarithm(x.into()) as f32
}

/// `x` to the power of `y`, for `x` from 0 on.
pub fn power(x: f32, y: f32) -> f32 {
    if y == 0.0 {
        return 1.0;
    }
    if x <= 0.0 {
        return 0.0;
    }
    power_of_2(logarithm(x.into()) * f64::from(y)) as f32
}

/// The arcsine in quarter turns.
pub fn arcsine(x: f32) -> f32 {
    let value = f64::from(x);
    let size = value.abs();
    if size.is_nan() || size > 1.0 {
        return f32::NAN;
    }
    // asin(x) = pi/2 - 2 asin(sqrt((1 - x) / 2)) keeps the series short.
    let result = if size <= 0.5 {
        arcsine_series(size) / FRAC_PI_2
    } else {
        1.0 - 2.0 * arcsine_series(((1.0 - size) * 0.5).sqrt()) / FRAC_PI_2
    };
    (if value < 0.0 { -result } else { result }) as f32
}

const fn arcsine_parts<const N: usize>() -> [f64; N] {
    let mut c = [0.0; N];
    let mut value = 1.0;
    let mut i = 0;
    while i < N {
        c[i] = value / (2 * i + 1) as f64;
        value *= (2 * i + 1) as f64 / (2 * i + 2) as f64;
        i += 1;
    }
    c
}

const ARCSINE: [f64; 16] = arcsine_parts();

fn arcsine_series(x: f64) -> f64 {
    x * polynomial(x * x, ARCSINE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(ours: f32, theirs: f64) -> bool {
        (f64::from(ours) - theirs).abs() <= theirs.abs() * 1e-7 + 1e-9
    }

    #[test]
    fn functions_are_as_exact_as_an_f32() {
        for i in -4000..4000 {
            let x = i as f32 * 0.00371;
            let angle = f64::from(x) * FRAC_PI_2;
            assert!(near(sine(x), angle.sin()), "sine of {x}");
            assert!(near(cosine(x), angle.cos()), "cosine of {x}");
            assert!(near(exp2(x), f64::from(x).exp2()), "2 to {x}");
            let positive = x.abs() * 37.0 + 1e-6;
            assert!(
                near(log2(positive), f64::from(positive).log2()),
                "log of {positive}"
            );
            let part = i as f32 / 4000.0;
            assert!(
                near(arcsine(part), f64::from(part).asin() / FRAC_PI_2),
                "arcsine of {part}"
            );
            assert!(near(
                power(part.abs(), 7.3),
                f64::from(part.abs()).powf(f64::from(7.3_f32))
            ));
        }
        assert_eq!([sine(1e30), cosine(1e30)], [0.0, 1.0]);
        assert!(sine(f32::INFINITY).is_nan() && log2(-1.0).is_nan() && arcsine(1.5).is_nan());
    }
}
