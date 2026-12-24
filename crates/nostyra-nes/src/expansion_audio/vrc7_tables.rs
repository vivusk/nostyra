//! Numbers of the VRC7's sound generator.

use std::f64::consts::PI;
use std::sync::OnceLock;

/// The chip's own instruments 1 to 15, in the order of the registers for number 0.
pub const INSTRUMENTS: [[u8; 8]; 15] = [
    [0x03, 0x21, 0x05, 0x06, 0xE8, 0x81, 0x42, 0x27],
    [0x13, 0x41, 0x14, 0x0D, 0xD8, 0xF6, 0x23, 0x12],
    [0x11, 0x11, 0x08, 0x08, 0xFA, 0xB2, 0x20, 0x12],
    [0x31, 0x61, 0x0C, 0x07, 0xA8, 0x64, 0x61, 0x27],
    [0x32, 0x21, 0x1E, 0x06, 0xE1, 0x76, 0x01, 0x28],
    [0x02, 0x01, 0x06, 0x00, 0xA3, 0xE2, 0xF4, 0xF4],
    [0x21, 0x61, 0x1D, 0x07, 0x82, 0x81, 0x11, 0x07],
    [0x23, 0x21, 0x22, 0x17, 0xA2, 0x72, 0x01, 0x17],
    [0x35, 0x11, 0x25, 0x00, 0x40, 0x73, 0x72, 0x01],
    [0xB5, 0x01, 0x0F, 0x0F, 0xA8, 0xA5, 0x51, 0x02],
    [0x17, 0xC1, 0x24, 0x07, 0xF8, 0xF8, 0x22, 0x12],
    [0x71, 0x23, 0x11, 0x06, 0x65, 0x74, 0x18, 0x16],
    [0x01, 0x02, 0xD3, 0x05, 0xC9, 0x95, 0x03, 0x02],
    [0x61, 0x63, 0x0C, 0x00, 0x94, 0xC0, 0x33, 0xF6],
    [0x21, 0x72, 0x0D, 0x00, 0xC1, 0xD5, 0x56, 0x06],
];

/// Twice the factor for the frequency.
pub const MULTIPLES: [u32; 16] = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];

/// How much quieter high notes are in the highest octave, in steps of 0.375 dB, by the upper
/// four bits of the frequency.
pub const KEY_SCALE: [i32; 16] = [
    0, 48, 64, 74, 80, 86, 90, 94, 96, 100, 102, 104, 106, 108, 110, 112,
];

/// Which of eight steps of the envelope's clock count, for the four rates in between.
pub const PATTERNS: [u8; 4] = [0b1010_1010, 0b1011_1010, 0b1110_1110, 0b1111_1110];

/// Logarithms have 256 steps for a factor of two.
const LOG_STEPS: f64 = 256.0;
/// Attenuation from which on nothing is left.
const SILENT: usize = 13 * 256;

pub struct Waves {
    /// Attenuation of a sine in a quarter of its period.
    sine: [u16; 256],
    amplitudes: Box<[i16; SILENT]>,
}

pub fn waves() -> &'static Waves {
    static WAVES: OnceLock<Waves> = OnceLock::new();
    WAVES.get_or_init(|| Waves {
        sine: std::array::from_fn(|i| {
            let sine = ((i as f64 + 0.5) * PI / 512.0).sin();
            (-sine.log2() * LOG_STEPS).round() as u16
        }),
        amplitudes: Box::new(std::array::from_fn(|i| {
            (f64::from(super::vrc7::FULL) * 2f64.powf(-(i as f64) / LOG_STEPS)).round() as i16
        })),
    })
}

impl Waves {
    /// The wave at `phase` (1024 to a period), so much quieter in steps of 0.375 dB.
    pub fn sample(&self, phase: i32, attenuation: i32, half: bool) -> i32 {
        const STEP: usize = 16;
        let negative = phase & 0x200 != 0;
        if negative && half {
            return 0;
        }
        let place = if phase & 0x100 != 0 { !phase } else { phase } & 0xFF;
        let quieter = usize::from(self.sine[place as usize]) + attenuation.max(0) as usize * STEP;
        let level: i32 = self.amplitudes.get(quieter).copied().unwrap_or(0).into();
        if negative {
            -level
        } else {
            level
        }
    }
}
