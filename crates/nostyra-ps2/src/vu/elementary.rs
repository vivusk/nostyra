//! The elementary functions of the second unit. How the console approximates sine, arc
//! tangent and the exponential is not described in public; these are the functions
//! themselves, calculated the same on every machine.

use super::pair::Word;
use super::Vector;
use crate::float;

fn number(bits: u32) -> f64 {
    f64::from(f32::from_bits(float::operand(bits)))
}

fn sine(x: f64) -> f64 {
    let square = x * x;
    let mut term = x;
    let mut sum = x;
    for n in 1..14 {
        let n = f64::from(n) * 2.0;
        term *= -square / (n * (n + 1.0));
        sum += term;
    }
    sum
}

fn arc_tangent(x: f64) -> f64 {
    // Halving the angle twice brings the series down quickly.
    let half = |x: f64| x / (1.0 + (1.0 + x * x).sqrt());
    let small = half(half(x));
    let square = small * small;
    let mut power = small;
    let mut sum = 0.0;
    for n in 0..20 {
        let sign = if n % 2 == 0 { 1.0 } else { -1.0 };
        sum += sign * power / f64::from(2 * n + 1);
        power *= square;
    }
    sum * 4.0
}

/// e to the power of minus x.
fn falling(x: f64) -> f64 {
    let x = x.clamp(-88.0, 88.0) / 256.0;
    let (mut term, mut sum) = (1.0, 1.0);
    for n in 1..14 {
        term *= -x / f64::from(n);
        sum += term;
    }
    for _ in 0..8 {
        sum *= sum;
    }
    sum
}

fn single(value: f64) -> u32 {
    float::operand((value as f32).to_bits())
}

/// The result of the instruction for the vector `s`.
pub fn elementary(op: Word, s: &Vector) -> u32 {
    use float::{add, divide, multiply, root};
    const ONE: u32 = 0x3F80_0000;
    let x = s[op.fsf()];
    let squares = || {
        let [x, y, z, _] = s.map(|v| multiply(v, v));
        add(add(x, y), z)
    };
    let inverse = |v: u32| {
        if float::operand(v) << 1 == 0 {
            v & 0x8000_0000 | float::LARGEST
        } else {
            divide(ONE, v)
        }
    };
    match op.number() {
        176 => squares(),
        177 => inverse(squares()),
        178 => root(squares()),
        179 => inverse(root(squares())),
        180 | 181 => {
            let y = s[if op.number() == 180 { 1 } else { 2 }];
            let x = number(s[0]);
            single(arc_tangent(if x == 0.0 { 0.0 } else { number(y) / x }))
        }
        182 => add(add(s[0], s[1]), add(s[2], s[3])),
        184 => root(x),
        185 => inverse(root(x)),
        186 => inverse(x),
        188 => single(sine(number(x).clamp(-10.0, 10.0))),
        189 => single(arc_tangent(number(x))),
        190 => single(falling(number(x))),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn functions_are_close() {
        for i in -100..=100 {
            let x = f64::from(i) / 64.0;
            assert!((sine(x) - x.sin()).abs() < 1e-12);
            assert!((arc_tangent(x) - x.atan()).abs() < 1e-12);
            assert!((falling(x) - (-x).exp()).abs() < 1e-9);
        }
    }
}
