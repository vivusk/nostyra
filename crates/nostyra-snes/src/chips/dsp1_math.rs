//! Fixed-point helpers of the DSP-1 program. Numbers are Q15; "normalized" values carry a
//! separate exponent.

/// Three quarters of a sine turn plus one: cosine reads a quarter turn further on.
const TABLE: usize = 256;

pub struct Tables {
    sine: [i16; TABLE],
    /// The angle's low byte in radians, for interpolation.
    radians: [i16; TABLE],
    /// 1/x for x from 0.5 to 1, the seed of the reciprocal.
    reciprocal: [i16; 128],
    /// Square root of n/64.
    root: [i16; 65],
}

impl Tables {
    pub fn new() -> Self {
        let q15 = |x: f64| (x * 32768.0).clamp(-32767.0, 32767.0);
        let step = std::f64::consts::PI / 128.0;
        Self {
            sine: std::array::from_fn(|i| q15((i as f64 * step).sin()) as i16),
            radians: std::array::from_fn(|i| (i as f64 * std::f64::consts::PI + 0.001) as i16),
            reciprocal: std::array::from_fn(|i| q15(128.0 / (128.0 + i as f64)).round() as i16),
            root: std::array::from_fn(|i| ((i as f64 / 64.0).sqrt() * 32767.0 + 0.001) as i16),
        }
    }

    pub fn sin(&self, angle: i16) -> i16 {
        if angle < 0 {
            return match angle.checked_neg() {
                Some(positive) => -self.sin(positive),
                None => 0,
            };
        }
        let (index, fraction) = split(angle);
        let slope = mul(self.radians[fraction], self.sine[index + 64]);
        (i32::from(self.sine[index]) + i32::from(slope)).min(32767) as i16
    }

    pub fn cos(&self, angle: i16) -> i16 {
        let Some(angle) = angle.checked_abs() else {
            return -32768;
        };
        let (index, fraction) = split(angle);
        let slope = mul(self.radians[fraction], self.sine[index]);
        (i32::from(self.sine[index + 64]) - i32::from(slope)).max(-32767) as i16
    }

    /// 1/x of a mantissa and exponent.
    pub fn inverse(&self, value: i16, exponent: i16) -> (i16, i16) {
        if value == 0 {
            return (0x7FFF, 0x002F);
        }
        let (mut mantissa, mut exponent) = (value.max(-32767).abs(), exponent);
        while mantissa < 0x4000 {
            mantissa <<= 1;
            exponent -= 1;
        }
        let mut result = if mantissa == 0x4000 {
            if value < 0 {
                return (-0x4000, 2 - exponent);
            }
            0x7FFF
        } else {
            // Two rounds of Newton's method from the table's estimate.
            let mut x = self.reciprocal[usize::from((mantissa - 0x4000) as u16 >> 7)];
            for _ in 0..2 {
                let error = mul(mantissa, x);
                x = x.wrapping_add(mul(x.wrapping_neg(), error)).wrapping_shl(1);
            }
            x
        };
        if value < 0 {
            result = -result;
        }
        (result, 1 - exponent)
    }

    /// Square root of a Q30 number. Sums that overflowed to a negative number have none.
    pub fn root(&self, square: i32) -> i16 {
        if square <= 0 {
            return 0;
        }
        let (mut mantissa, exponent) = normalize_long(square);
        if exponent & 1 != 0 {
            mantissa = mul(mantissa, 0x4000);
        }
        let index = usize::from(mul(mantissa, 0x40) as u16).min(self.root.len() - 2);
        let (low, high) = (i32::from(self.root[index]), i32::from(self.root[index + 1]));
        let fraction = i32::from(mantissa & 0x1FF);
        (((((high - low) * fraction) >> 9) + low) >> (exponent >> 1)) as i16
    }
}

fn split(angle: i16) -> (usize, usize) {
    (
        usize::from(angle as u16 >> 8),
        usize::from(angle as u16 & 0xFF),
    )
}

/// Q15 product.
#[inline]
pub fn mul(a: i16, b: i16) -> i16 {
    ((i32::from(a) * i32::from(b)) >> 15) as i16
}

/// Product with all its bits.
#[inline]
pub fn wide(a: i16, b: i16) -> i32 {
    i32::from(a) * i32::from(b)
}

/// Shifts out redundant sign bits; the shift is taken off the exponent.
pub fn normalize(value: i16, exponent: i16) -> (i16, i16) {
    let shift = if value < 0 {
        value.leading_ones() - 1
    } else {
        value.leading_zeros() - 1
    };
    ((i32::from(value) << shift) as i16, exponent - shift as i16)
}

/// The same for a Q30 number: Q15 mantissa and the shift that made it.
pub fn normalize_long(value: i32) -> (i16, i16) {
    let (high, low) = (value >> 15, value & 0x7FFF);
    let shift = if value < 0 {
        value.leading_ones() as i16 - 2
    } else {
        value.leading_zeros() as i16 - 2
    };
    let shift = shift.clamp(0, 30);
    let mantissa = match shift {
        // The original DSP-1 has a wrong bit in its table of powers, which loses the low
        // part of numbers shifted by exactly four (the 1B corrected it). Games were made
        // with these results.
        0 | 4 => high << shift,
        1..=15 => (high << shift) + (low >> (15 - shift)),
        _ => low << (shift - 15),
    };
    (mantissa as i16, shift)
}

/// A mantissa and exponent back to a plain number, saturated.
pub fn saturate(value: i16, exponent: i16) -> i16 {
    match exponent {
        1.. if value > 0 => 32767,
        1.. if value < 0 => -32767,
        ..=-1 => value >> (-exponent).min(15),
        _ => value,
    }
}

/// Right shift the way the chip does it: a product with a power of two, where the largest
/// Q15 number has to stand in for one.
pub fn shift_down(value: i16, shift: i16) -> i16 {
    match shift {
        ..=0 => mul(value, 0x7FFF),
        _ => value >> shift.min(15),
    }
}
