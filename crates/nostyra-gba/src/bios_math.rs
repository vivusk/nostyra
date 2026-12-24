//! The BIOS' calculations.

use std::f64::consts::TAU;

/// Quotient, remainder and the quotient without its sign; and how long it takes.
pub fn divide(a: i32, b: i32) -> ([u32; 3], u64) {
    if b == 0 {
        // The real one hangs for most numbers.
        let sign = if a < 0 { -1 } else { 1 };
        return ([sign as u32, a as u32, 1], 100);
    }
    let quotient = a.wrapping_div(b);
    let remainder = a.wrapping_rem(b);
    let bits = b
        .unsigned_abs()
        .leading_zeros()
        .saturating_sub(a.unsigned_abs().leading_zeros());
    let cycles = 25 + 13 * u64::from(bits + 1);
    (
        [quotient as u32, remainder as u32, quotient.unsigned_abs()],
        cycles,
    )
}

pub fn square_root(value: u32) -> u32 {
    value.isqrt()
}

/// Of a tangent with 14 fractional bits; a right angle is 0x4000. Good from -45 to 45
/// degrees.
pub fn arc_tangent(tangent: i32) -> i32 {
    const FACTORS: [i32; 7] = [0x390, 0x91C, 0xFB6, 0x16AA, 0x2081, 0x3651, 0xA2F9];
    let square = tangent
        .wrapping_mul(tangent)
        .wrapping_shr(14)
        .wrapping_neg();
    let sum = FACTORS.into_iter().fold(0xA9i32, |sum, factor| {
        (sum.wrapping_mul(square) >> 14).wrapping_add(factor)
    });
    tangent.wrapping_mul(sum) >> 16
}

/// The angle of a point, 0 to 0xFFFF for a full circle.
pub fn arc_tangent_2(x: i32, y: i32) -> u32 {
    let ratio = |a: i32, b: i32| arc_tangent(a.wrapping_shl(14).wrapping_div(b));
    let angle = match (x, y) {
        (0.., 0) => 0,
        (_, 0) => 0x8000,
        (0, 0..) => 0x4000,
        (0, _) => 0xC000,
        _ if x.unsigned_abs() >= y.unsigned_abs() => {
            let turn = match (x > 0, y > 0) {
                (true, true) => 0,
                (true, false) => 0x1_0000,
                _ => 0x8000,
            };
            ratio(y, x) + turn
        }
        _ => {
            let turn = if y > 0 { 0x4000 } else { 0xC000 };
            turn - ratio(x, y)
        }
    };
    angle as u32 & 0xFFFF
}

/// Sine with 14 fractional bits; a circle has 256 steps.
pub fn sine(angle: u8) -> i32 {
    ((f64::from(angle) * TAU / 256.0).sin() * 16384.0) as i32
}

/// The rate at which to play a sample recorded at key 60 (times 1024) for another key.
pub fn note_frequency(recorded: u32, key: u32, fine: u32) -> u32 {
    let steps = 180.0 - f64::from(key) - f64::from(fine) / 256.0;
    (f64::from(recorded) / (steps / 12.0).exp2()) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn division_has_the_sign_of_the_dividend() {
        assert_eq!(divide(-7, 2).0, [-3i32 as u32, -1i32 as u32, 3]);
        assert_eq!(divide(7, -2).0, [-3i32 as u32, 1, 3]);
        assert_eq!(divide(i32::MIN, -1).0[2], 0x8000_0000);
        assert_eq!(divide(5, 0).0, [1, 5, 1]);
    }

    #[test]
    fn angles_go_round_the_circle() {
        let points = [
            (1000, 0),
            (1000, 1000),
            (0, 1000),
            (-1000, 1000),
            (-1000, 0),
            (-1000, -1000),
            (0, -1000),
            (1000, -1000),
        ];
        for (index, (x, y)) in points.into_iter().enumerate() {
            let angle = arc_tangent_2(x, y) as i32;
            assert!(
                (angle - 0x2000 * index as i32).abs() <= 8,
                "{x}, {y}: {angle:#x}"
            );
        }
        assert_eq!(
            [0, 1, 2, 64, 128, 192].map(sine),
            [0, 402, 803, 16384, 0, -16384]
        );
        assert_eq!(square_root(99), 9);
        assert_eq!(square_root(u32::MAX), 0xFFFF);
    }
}
