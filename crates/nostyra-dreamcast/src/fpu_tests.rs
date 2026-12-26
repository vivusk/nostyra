//! The arithmetic against a second one with whole numbers only.

use super::*;

const ZERO: u32 = fpscr::TO_ZERO;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    /// Numbers of all sizes, and often those where something special happens.
    fn number(&mut self) -> u32 {
        let bits = self.next();
        match self.next() % 16 {
            0 => bits & SIGN,
            1 => bits & SIGN | 0x7F80_0000,
            2 => bits & 0x807F_FFFF,
            3 => bits | 0x7F80_0000,
            4 => bits & 0xFF80_0000,
            5 => bits | 0x007F_FFFF,
            // Not far from 1.
            6..=11 => bits & 0x81FF_FFFF | 0x3E00_0000,
            _ => bits,
        }
    }
}

/// `whole * 2^power`, with a sign; `more` if a bit of the true value is missing at the end.
fn round(is_negative: bool, whole: u128, power: i32, more: bool, mode: u32) -> u32 {
    let sign = u32::from(is_negative) << 31;
    if whole == 0 {
        return sign;
    }
    let digits = 128 - whole.leading_zeros() as i32;
    let extra = digits - 24;
    let (mut kept, rest_is) = if extra > 0 {
        let kept = whole >> extra;
        let rest = whole & ((1 << extra) - 1);
        let half = 1_u128 << (extra - 1);
        let above = rest > half || rest == half && more;
        (kept, (above, rest == half && !more))
    } else {
        (whole << -extra, (false, false))
    };
    // What is too small counts as zero before it is rounded.
    let mut exponent = power + extra + 23 + 127;
    if mode & ZERO == 0 && (rest_is.0 || rest_is.1 && kept & 1 == 1) {
        kept += 1;
        if kept == 1 << 24 {
            kept >>= 1;
            exponent += 1;
        }
    }
    if exponent <= 0 {
        sign
    } else if exponent >= 255 {
        sign | if mode & ZERO == 0 {
            0x7F80_0000
        } else {
            0x7F7F_FFFF
        }
    } else {
        sign | (exponent as u32) << 23 | kept as u32 & 0x7F_FFFF
    }
}

/// Sign, whole number and power of an ordinary number or zero.
fn parts(bits: u32) -> Option<(bool, u128, i32)> {
    let exponent = (bits >> 23 & 255) as i32;
    match exponent {
        255 => None,
        0 => Some((bits >> 31 != 0, 0, 0)),
        _ => Some((
            bits >> 31 != 0,
            u128::from(bits & 0x7F_FFFF | 0x80_0000),
            exponent - 127 - 23,
        )),
    }
}

/// Exact sum of two whole numbers with powers.
fn exact_sum(a: (bool, u128, i32), b: (bool, u128, i32), mode: u32) -> u32 {
    let (a, b) = if a.1 != 0 && (b.1 == 0 || a.2 >= b.2) {
        (a, b)
    } else {
        (b, a)
    };
    if a.1 == 0 {
        return u32::from(a.0 && b.0) << 31;
    }
    if b.1 == 0 {
        return round(a.0, a.1, a.2, false, mode);
    }
    // `b` lies lower. If it is far below, only its last bit is kept.
    let shift = (a.2 - b.2) as u32;
    let (high, low, power, more) = if shift <= 70 {
        (a.1 << shift, b.1, b.2, false)
    } else {
        (a.1 << 70, 0, a.2 - 70, true)
    };
    if a.0 == b.0 {
        round(a.0, high + low, power, more, mode)
    } else if high == low && !more {
        0
    } else if high >= low {
        // One less, and a rest: the same as a bit taken away.
        round(a.0, high - low - u128::from(more), power, more, mode)
    } else {
        round(b.0, low - high, power, more, mode)
    }
}

#[test]
fn results_are_rounded_like_exact_ones() {
    let mut random = Random(1);
    let mut checked = 0;
    for _ in 0..400_000 {
        let [a, b, c] = [random.number(), random.number(), random.number()];
        let mode = random.next() & ZERO;
        let (Some(x), Some(y), Some(z)) = (parts(a), parts(b), parts(c)) else {
            continue;
        };
        checked += 1;
        let is_same = |name: &str, own: u32, exact: u32| {
            // Rounded up to the smallest number, or not: computers look at that differently.
            let is_smallest = exact & !SIGN == 0x0080_0000 || own & !SIGN == 0x0080_0000;
            assert!(
                own == exact || is_smallest,
                "{name} {a:08X} {b:08X} {c:08X} mode {mode}: {own:08X}, not {exact:08X}"
            );
        };
        is_same("add", add(a, b, mode), exact_sum(x, y, mode));
        is_same("sub", sub(a, b, mode), exact_sum(x, (!y.0, y.1, y.2), mode));
        let product = (x.0 != y.0, x.1 * y.1, x.2 + y.2);
        is_same(
            "mul",
            mul(a, b, mode),
            round(product.0, product.1, product.2, false, mode),
        );
        is_same("fmac", mul_add(a, b, c, mode), exact_sum(product, z, mode));
        if let Some(whole) = (x.1 << 60).checked_div(y.1) {
            let rest = (x.1 << 60) % y.1;
            let exact = round(x.0 != y.0, whole, x.2 - 60 - y.2, rest != 0, mode);
            is_same("div", div(a, b, mode), exact);
        }
        if !x.0 {
            // An even power, so that half of it is whole.
            let odd = x.2.rem_euclid(2);
            let whole = x.1 << (60 + odd);
            let root = whole.isqrt();
            let exact = round(
                false,
                root,
                (x.2 - odd - 60) / 2,
                root * root != whole,
                mode,
            );
            is_same("sqrt", sqrt(a, mode), exact);
        }
    }
    assert!(checked > 200_000);
}

#[test]
fn special_numbers_have_one_form() {
    const INFINITE: u32 = 0x7F80_0000;
    for mode in [0, ZERO] {
        assert_eq!(add(INFINITE, INFINITE | SIGN, mode), NAN);
        assert_eq!(mul(0, INFINITE, mode), NAN);
        assert_eq!(div(0, 0, mode), NAN);
        assert_eq!(sqrt(0xBF80_0000, mode), NAN);
        assert_eq!(add(0x7F80_0001, 0, mode), NAN);
        assert_eq!(div(0x3F80_0000, 0, mode), INFINITE);
        assert_eq!(mul(INFINITE, 0xC000_0000, mode), INFINITE | SIGN);
        // Too small to have all digits: zero, on the way in and out.
        assert_eq!(add(0x0040_0000, 0, mode), 0);
        assert_eq!(mul(0x0080_0000, 0x3F00_0000, mode), 0);
    }
    assert_eq!(mul(0x7F00_0000, 0x7F00_0000, ZERO), 0x7F7F_FFFF);
    assert_eq!(to_integer(0x4F00_0000), 0x7FFF_FFFF);
    assert_eq!(to_integer(0xBFC0_0000), u32::MAX);
}

#[test]
fn sines_are_the_nearest_ones() {
    let sines = Sines::new();
    for angle in (0..0x1_0000_u32).step_by(7) {
        let radians = f64::from(angle) * std::f64::consts::PI / 32768.0;
        let [sine, cosine] = sines
            .both(angle)
            .map(|bits| f64::from(f32::from_bits(bits)));
        assert!((sine - radians.sin()).abs() < 4e-8, "{angle:X}");
        assert!((cosine - radians.cos()).abs() < 4e-8, "{angle:X}");
    }
    assert_eq!(sines.both(0x4000), [0x3F80_0000, 0]);
    assert_eq!(sines.both(0x8000), [0, 0xBF80_0000]);
}
