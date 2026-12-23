//! The ST010's internal tables, calculated.

use std::f64::consts::PI;

const SCALE_LINES: usize = 176;
const SIDE: usize = 32;

/// Sine entries where the chip's table is one below or above the rounded value.
const SINE_BELOW: [usize; 4] = [120, 131, 147, 163];
const SINE_ABOVE: [usize; 12] = [206, 227, 231, 234, 238, 239, 241, 244, 246, 248, 252, 254];

pub struct Tables {
    sine: [i16; 256],
    /// Angles of small vectors, by `across` and `along`.
    angles: [[u8; SIDE]; SIDE],
    /// Size of the ground on each line of the screen.
    pub scale: [i16; SCALE_LINES],
}

/// A vector turned into the first quadrant and made small.
pub struct Direction {
    pub along: i16,
    pub across: i16,
    pub quadrant: u16,
    pub angle: u16,
}

impl Tables {
    pub fn new() -> Self {
        let sine = |i: usize| {
            let exact = ((i as f64 * PI / 128.0).sin() * 32767.0).round() as i16;
            exact - i16::from(SINE_BELOW.contains(&i)) + i16::from(SINE_ABOVE.contains(&i))
        };
        let angle = |across: usize, along: usize| match (across, along) {
            (0, _) | (_, 0) => 0x80,
            // Two entries of the chip's table are off.
            (8, 31) => 0xB5,
            (9, 10) => 0xA0,
            _ => 0x80 + ((along as f64).atan2(across as f64) * 128.0 / PI).round() as u8,
        };
        Self {
            sine: std::array::from_fn(sine),
            angles: std::array::from_fn(|y| std::array::from_fn(|x| angle(y, x))),
            scale: std::array::from_fn(|line| (7885.0 / (line as f64 + 8.8)).round() as i16),
        }
    }

    /// Angles are 16 bits for a full turn; the table uses the upper eight.
    pub fn sin(&self, angle: i16) -> i16 {
        self.sine[usize::from(angle as u16 >> 8)]
    }

    pub fn cos(&self, angle: i16) -> i16 {
        self.sin(angle.wrapping_add(0x4000))
    }

    pub fn angle_of(&self, x: i16, y: i16) -> Direction {
        let (mut along, mut across, mut quadrant) = match (x < 0, y < 0) {
            (true, true) => (x.wrapping_neg(), y.wrapping_neg(), 0x8000),
            (true, false) => (y, x.wrapping_neg(), 0xC000),
            (false, true) => (y.wrapping_neg(), x, 0x4000),
            (false, false) => (x, y, 0u16),
        };
        while along > 0x1F || across > 0x1F {
            for side in [&mut along, &mut across] {
                if *side > 1 {
                    *side >>= 1;
                }
            }
        }
        if across == 0 {
            quadrant = quadrant.wrapping_add(0x4000);
        }
        let entry = self.angles[across as usize & (SIDE - 1)][along as usize & (SIDE - 1)];
        Direction {
            along,
            across,
            quadrant,
            angle: u16::from(entry) << 8 ^ quadrant,
        }
    }
}
