//! The CX4's internal data ROM: 1024 numbers of 24 bits, all of them plain mathematics.

use std::f64::consts::PI;

const LARGEST: u32 = 0xFF_FFFF;

pub fn data_rom() -> [u32; 1024] {
    std::array::from_fn(|index| {
        let quarter = (index & 0x7F) as f64;
        let angle = quarter * PI / 256.0;
        let entry = (index & 0xFF) as f64;
        let value = match index {
            0x000 => return LARGEST,
            0x001..=0x0FF => f64::from(0x80_0000) / entry,
            0x100..=0x1FF => entry.sqrt() * f64::from(0x10_0000),
            0x200..=0x27F => angle.sin() * f64::from(0x100_0000),
            0x280..=0x2FF => (quarter / 128.0).asin() * f64::from(0x100_0000) / PI,
            0x300..=0x37F => angle.tan() * f64::from(0x1_0000),
            _ => angle.cos() * f64::from(0x100_0000),
        };
        // The chip's numbers are cut off, not rounded. The nudge is for the tangent of 45
        // degrees, which floating point puts just below the 1 it is.
        ((value + 1e-6) as u32).min(LARGEST)
    })
}

#[cfg(test)]
mod tests {
    use super::data_rom;

    /// Mega Man X2 and X3 add up the bytes at power-on and stop if they get anything else.
    #[test]
    fn adds_up_to_what_the_games_check() {
        let sum: u32 = data_rom()
            .iter()
            .flat_map(|entry| entry.to_le_bytes())
            .map(u32::from)
            .sum();
        assert_eq!(sum, 0x05_4336);
    }
}
