//! The settings chip of a console that never existed: a header, data for the radio, and
//! what the user chose. The programs in it are missing: nobody runs them.

use crate::startup::checksum;

pub const SIZE: usize = 0x4_0000;
/// The header and the data for the radio. Behind it is nothing up to [`END`].
const HEADER: usize = 0x200;
/// The part from here on can be written.
pub const END: usize = 0x3_FA00;
pub const END_SIZE: usize = SIZE - END;
const SETTINGS: usize = 0x3_FE00;
/// How much of the settings is copied to main memory at the start.
pub const SETTINGS_SIZE: usize = 0x70;

const NAME: &str = "Nostyra";
const ENGLISH: u16 = 1;

/// The touch screen's own coordinates are 16 times those of the picture. Two points of it,
/// as the settings have them: the screen counts from 1.
const CORNERS: [(u8, u8); 2] = [(33, 33), (225, 161)];

/// Writes numbers and texts one after another.
struct Writer<'a>(&'a mut [u8]);

impl Writer<'_> {
    fn bytes(&mut self, at: usize, bytes: &[u8]) {
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn half(&mut self, at: usize, value: u16) {
        self.bytes(at, &value.to_le_bytes());
    }

    /// The checksum of `range` goes to `at`.
    fn seal(&mut self, at: usize, range: std::ops::Range<usize>, start: u16) {
        let sum = checksum(start, &self.0[range]);
        self.half(at, sum);
    }
}

pub fn settings() -> [u8; SETTINGS_SIZE] {
    let mut settings = [0; SETTINGS_SIZE];
    let mut writer = Writer(&mut settings);
    // Version, colour, birthday.
    writer.bytes(0, &[5, 0, 11, 1, 1]);
    for (i, letter) in NAME.encode_utf16().enumerate() {
        writer.half(6 + 2 * i, letter);
    }
    writer.half(0x1A, NAME.len() as u16);
    for (i, (x, y)) in CORNERS.into_iter().enumerate() {
        let at = 0x58 + 6 * i;
        writer.half(at, u16::from(x - 1) << 4);
        writer.half(at + 2, u16::from(y - 1) << 4);
        writer.bytes(at + 4, &[x, y]);
    }
    // The upper bits say that all has been set up.
    writer.half(0x64, ENGLISH | 3 << 4 | 0xEC00);
    settings
}

pub fn make() -> Vec<u8> {
    let mut chip = vec![0xFF; HEADER];
    let mut writer = Writer(&mut chip);
    // No programs: places and checksums are 0.
    writer.bytes(0, &[0; 0x1D]);
    writer.bytes(8, b"NSTY");
    writer.half(0x14, 2 << 12);
    writer.half(0x20, (SETTINGS / 8) as u16);
    writer.bytes(0x22, &[0; 6]);
    // The radio: an address for private use and all usual channels, no tuning.
    writer.bytes(0x2C, &[0; 0x138]);
    writer.half(0x2C, 0x138);
    writer.bytes(0x36, &[0x02, 0x4E, 0x53, 0x54, 0x59, 0x01]);
    writer.half(0x3C, 0x3FFE);
    writer.half(0x3E, 0xFFFF);
    writer.bytes(0x40, &[2, 0x18, 0x0C, 1]);
    writer.seal(0x2A, 0x2C..0x164, 0);
    chip
}

/// From [`END`] on.
pub fn make_end() -> [u8; END_SIZE] {
    let mut chip = [0xFF; END_SIZE];
    let mut writer = Writer(&mut chip);
    // Three access points, none set up.
    for area in [0, 0x100, 0x200] {
        writer.bytes(area, &[0; 0x100]);
        writer.0[area + 0xE7] = 0xFF;
        writer.seal(area + 0xFE, area..area + 0xFE, 0);
    }
    for copy in 0..2 {
        let area = SETTINGS - END + 0x100 * copy;
        writer.bytes(area, &settings());
        writer.half(area + 0x70, copy as u16);
        writer.seal(area + 0x72, area..area + 0x70, 0xFFFF);
    }
    chip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_copies_of_the_settings_are_intact() {
        let chip = make_end();
        for area in [SETTINGS - END, SETTINGS - END + 0x100] {
            let sum = checksum(0xFFFF, &chip[area..area + 0x70]);
            assert_eq!(chip[area + 0x72..area + 0x74], sum.to_le_bytes());
        }
    }
}
