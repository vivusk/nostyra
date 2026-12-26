//! Bump maps: textures that do not say which colour a texel has, but where it faces. Section
//! 3.4.7.3 of the system's manual.

use std::sync::OnceLock;

use crate::fpu::sine_in_quarter;

/// Parts of a quarter turn that angles are given in, at most.
const QUARTER: usize = 256;
const ONE: i32 = 1 << 14;

/// The light that falls on a triangle: how much is always there, how much comes from above and
/// how much from the side, and from which side.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Light([u8; 4]);

/// Sines of a quarter turn, as whole numbers so that every computer gets the same.
fn sines() -> &'static [i32; QUARTER + 1] {
    static SINES: OnceLock<[i32; QUARTER + 1]> = OnceLock::new();
    SINES.get_or_init(|| {
        std::array::from_fn(|i| {
            let sine = sine_in_quarter(i as u32, QUARTER as u32);
            (sine * f64::from(ONE) + 0.5) as i32
        })
    })
}

/// 255 stands for 256.
fn angle(byte: u8) -> usize {
    usize::from(byte) + usize::from(byte == 255)
}

impl Light {
    /// From the word that other triangles have their offset colour in.
    pub fn new(word: u32) -> Self {
        Self(word.to_be_bytes())
    }

    /// The colour of a texel: white, with the brightness as its alpha.
    pub fn shine(self, texel: u32) -> u32 {
        let [always, above, aside, from] = self.0;
        let [.., up, around] = texel.to_be_bytes();
        let (sines, up) = (sines(), angle(up));
        // Quarter turns, and what is left of the last one.
        let turn = (angle(around) + 256 - angle(from)) * 4 % (4 * QUARTER);
        let (quarter, rest) = (turn / QUARTER, turn % QUARTER);
        let toward = match quarter {
            0 => sines[QUARTER - rest],
            1 => -sines[rest],
            2 => -sines[QUARTER - rest],
            _ => sines[rest],
        };
        let level = (sines[QUARTER - up] * toward) >> 14;
        let sum = i32::from(above) * sines[up] + i32::from(aside) * level;
        let bright = i32::from(always) + ((sum + ONE / 2) >> 14);
        (bright.clamp(0, 255) as u32) << 24 | 0x00FF_FFFF
    }
}

#[cfg(test)]
mod tests {
    use super::Light;

    /// The formula of the manual, with the computer's own functions.
    fn by_the_book([k1, k2, k3, q]: [u8; 4], [s, r]: [u8; 2]) -> f64 {
        use std::f64::consts::PI;
        let angle = |byte: u8| if byte == 255 { 256.0 } else { f64::from(byte) };
        let (s, r, q) = (
            angle(s) / 256.0 * PI / 2.0,
            angle(r) / 256.0 * 2.0 * PI,
            angle(q) / 256.0 * 2.0 * PI,
        );
        let [k1, k2, k3] = [k1, k2, k3].map(f64::from);
        (k1 + k2 * s.sin() + k3 * s.cos() * (r - q).cos()).clamp(0.0, 255.0)
    }

    #[test]
    fn light_is_as_bright_as_the_manual_says() {
        for light in [
            [0, 255, 0, 0],
            [0, 0, 255, 0],
            [0, 0, 255, 200],
            [127, 90, 90, 255],
            [255, 0, 0, 7],
            [30, 200, 150, 64],
        ] {
            for s in (0..=255).step_by(5) {
                for r in 0..=255 {
                    let texel = u32::from(s) << 8 | u32::from(r);
                    let color = Light::new(u32::from_be_bytes(light)).shine(texel);
                    assert_eq!(color & 0xFF_FFFF, 0xFF_FFFF);
                    let expected = by_the_book(light, [s, r]);
                    let difference = f64::from(color >> 24) - expected;
                    assert!(difference.abs() < 0.52, "{light:?} {s} {r}: {difference}");
                }
            }
        }
    }
}
