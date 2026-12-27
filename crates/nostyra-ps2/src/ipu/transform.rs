//! From coefficients to samples: the inverse cosine transform, in whole numbers so that
//! every machine gives the same.

/// Half the cosines of 1/16 to 7/16 of a half turn, in 1/8192.
const C: [i32; 8] = [0, 4017, 3784, 3406, 2896, 2276, 1567, 799];

type Rows = [[i32; 8]; 8];

/// One direction, all eight columns at a time.
#[inline(always)]
fn pass(s: &Rows, shift: u32) -> Rows {
    let mut out = [[0; 8]; 8];
    let half = 1 << (shift - 1);
    for i in 0..8 {
        let s: [i32; 8] = std::array::from_fn(|row| s[row][i]);
        let sum = |parts: [(i32, usize); 4], first: usize| {
            parts.iter().enumerate().fold(0i32, |sum, (n, (sign, c))| {
                sum.wrapping_add(s[first + n * 2].wrapping_mul(sign * C[*c]))
            })
        };
        let middle = [
            sum([(1, 4), (1, 2), (1, 4), (1, 6)], 0),
            sum([(1, 4), (1, 6), (-1, 4), (-1, 2)], 0),
            sum([(1, 4), (-1, 6), (-1, 4), (1, 2)], 0),
            sum([(1, 4), (-1, 2), (1, 4), (-1, 6)], 0),
        ];
        let sides = [
            sum([(1, 1), (1, 3), (1, 5), (1, 7)], 1),
            sum([(1, 3), (-1, 7), (-1, 1), (-1, 5)], 1),
            sum([(1, 5), (-1, 1), (1, 7), (1, 3)], 1),
            sum([(1, 7), (-1, 5), (1, 3), (-1, 1)], 1),
        ];
        for n in 0..4 {
            let middle = middle[n].wrapping_add(half);
            out[n][i] = middle.wrapping_add(sides[n]) >> shift;
            out[7 - n][i] = middle.wrapping_sub(sides[n]) >> shift;
        }
    }
    out
}

fn turned(rows: &Rows) -> Rows {
    std::array::from_fn(|i| std::array::from_fn(|j| rows[j][i]))
}

/// Samples between -256 and 255, by row.
pub fn samples(coefficients: &[i16; 64]) -> [[i16; 8]; 8] {
    if coefficients[1..].iter().all(|c| *c == 0) {
        // A flat block: an eighth of the first coefficient everywhere.
        let level = (i32::from(coefficients[0]) + 4) >> 3;
        return [[level.clamp(-256, 255) as i16; 8]; 8];
    }
    let rows: Rows =
        std::array::from_fn(|i| std::array::from_fn(|j| i32::from(coefficients[i * 8 + j])));
    let rows = turned(&pass(&turned(&pass(&rows, 9)), 17));
    rows.map(|row| row.map(|sample| sample.clamp(-256, 255) as i16))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against the formula of the standard, for coefficients as pictures have them.
    #[test]
    fn close_to_the_formula() {
        let mut seed = 1u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            seed >> 16
        };
        let (mut worst, mut wrong) = (0.0f64, 0);
        for _ in 0..500 {
            let mut c = [0i16; 64];
            for _ in 0..next() % 20 + 1 {
                c[(next() % 64) as usize] = (next() % 600) as i16 - 300;
            }
            let got = samples(&c);
            for (y, line) in got.iter().enumerate() {
                for (x, sample) in line.iter().enumerate() {
                    let mut sum = 0.0;
                    for v in 0..8 {
                        for u in 0..8 {
                            let half = |n: usize| if n == 0 { 0.5f64.sqrt() } else { 1.0 };
                            let wave = |n: usize, at: usize| {
                                ((2 * at + 1) as f64 * n as f64 * std::f64::consts::PI / 16.0).cos()
                            };
                            sum += half(u) * half(v) * f64::from(c[v * 8 + u]) / 4.0
                                * wave(u, x)
                                * wave(v, y);
                        }
                    }
                    let sum = sum.clamp(-256.0, 255.0);
                    let off = (f64::from(*sample) - sum).abs();
                    worst = worst.max(off);
                    wrong += u32::from(off > 0.56);
                }
            }
        }
        assert!(worst < 0.8, "off by {worst}");
        assert!(wrong < 32, "{wrong} of 32000 rounded the wrong way");
    }
}
