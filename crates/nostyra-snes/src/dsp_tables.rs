//! S-DSP constant tables.

/// Samples between envelope or noise steps for each 5-bit rate (0 = never).
pub const RATE_PERIODS: [u16; 32] = [
    0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32,
    24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1,
];

/// The rates share one counter; these offsets keep them from stepping together.
pub const RATE_OFFSETS: [u16; 32] = [
    0, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040,
    536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 0, 0,
];

/// Length of the shared counter's cycle.
pub const COUNTER_RANGE: u16 = 2048 * 5 * 3;

/// The 4-tap Gaussian interpolation kernel, 512 points.
///
/// Computed from the window function that reproduces the hardware's table, normalised so
/// every phase's four taps add up to 2048.
pub fn gaussian() -> Box<[[i16; 4]; 256]> {
    use std::f64::consts::PI;
    let mut raw = [0.0f64; 512];
    for (n, slot) in raw.iter_mut().rev().enumerate() {
        let k = 0.5 + n as f64;
        let sinc = (PI * k * 1.280 / 1024.0).sin();
        let first = ((PI * k * 2.000 / 1023.0).cos() - 1.0) * 0.50;
        let second = ((PI * k * 4.000 / 1023.0).cos() - 1.0) * 0.08;
        *slot = sinc * (first + second + 1.0) / k;
    }
    let mut table = [0i16; 512];
    for phase in 0..128 {
        let taps = [phase, phase + 256, 511 - phase, 255 - phase];
        let scale = 2048.0 / taps.iter().map(|&t| raw[t]).sum::<f64>();
        for t in taps {
            table[t] = (raw[t] * scale + 0.5).floor() as i16;
        }
    }
    let mut kernel = Box::new([[0; 4]; 256]);
    for (phase, taps) in kernel.iter_mut().enumerate() {
        *taps = [
            table[255 - phase],
            table[511 - phase],
            table[256 + phase],
            table[phase],
        ];
    }
    kernel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaussian_matches_known_hardware_values() {
        let kernel = gaussian();
        assert_eq!(kernel[0][1], 0x519);
        assert_eq!(kernel[0][3], 0);
        for taps in kernel.iter() {
            let sum: i32 = taps.iter().map(|&t| i32::from(t)).sum();
            assert!((2046..=2050).contains(&sum), "{sum}");
        }
    }
}
