//! What the owner of the console has set, which programs ask for: ps2sdk's `osd_config.h`
//! and `osd_config.c`.

use crate::console::Console;

/// The console's own clock always shows the time in Japan. Programs add what lies between
/// there and here.
const JAPAN: i64 = 9 * 60 * 60;

/// Any language but Japanese, for programs that know only these two.
const NOT_JAPANESE: u32 = 1 << 4;
/// The settings have a language and a time zone.
const SECOND_VERSION: u32 = 1 << 13;
const ENGLISH: u32 = 1;
const LANGUAGE: u32 = 16;
/// In minutes, with a sign, up to the end of the word.
const ZONE: u32 = 21;

/// The two words of settings. In the second are how to write dates and times, year first
/// and 24 hours, a version that is always 2, and the language again.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    first: u32,
    second: u32,
}

kept!(Settings { first, second });

impl Default for Settings {
    fn default() -> Self {
        Self {
            first: NOT_JAPANESE | SECOND_VERSION | ENGLISH << LANGUAGE,
            second: 2 << 16 | ENGLISH << 24,
        }
    }
}

impl Console {
    /// Sets the clock and the time zone: seconds since 1970, in Greenwich and here.
    pub fn set_clock(&mut self, greenwich: i64, here: i64) {
        self.side.set_clock(greenwich + JAPAN);
        // Summer time is part of the difference.
        let minutes = (here - greenwich + 30).div_euclid(60) as u32;
        let settings = &mut self.kernel.settings;
        settings.first = settings.first & ((1 << ZONE) - 1) | minutes << ZONE;
    }

    /// Calls 0x4A and 0x4B: takes or gives the first word.
    pub(super) fn first_settings(&mut self, to: u32, changes: bool) {
        if changes {
            self.kernel.settings.first = self.read32(to);
        } else {
            self.write32(to, self.kernel.settings.first);
        }
    }

    /// Calls 0x6E and 0x6F: takes or gives some bytes of the second word.
    pub(super) fn second_settings(&mut self, to: u32, size: u32, from: u32, changes: bool) {
        let mut bytes = self.kernel.settings.second.to_le_bytes();
        let places = bytes.iter_mut().skip(from as usize).take(size as usize);
        for (at, byte) in (0..).zip(places) {
            let to = to.wrapping_add(at);
            if changes {
                *byte = self.read8(to);
            } else {
                self.write8(to, *byte);
            }
        }
        self.kernel.settings.second = u32::from_le_bytes(bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What ps2sdk's `configConvertToLocalTime` adds to the console's clock.
    fn zone(console: &Console) -> i32 {
        console.kernel.settings.first as i32 >> ZONE
    }

    #[test]
    fn programs_come_to_the_time_here() {
        let greenwich = 1_709_251_199; // 29 February 2024, 23:59:59
        for minutes in [7 * 60, -210, 0, 14 * 60, -12 * 60, 345] {
            let mut console = Console::new();
            console.set_clock(greenwich, greenwich + minutes * 60);
            assert_eq!(i64::from(zone(&console)), minutes);
            let [_, _, minute, hour, ..] = console.side.time_and_date();
            assert_eq!([hour, minute], [0x08, 0x59], "the time in Japan");
            assert_eq!(console.kernel.settings.first >> LANGUAGE & 31, ENGLISH);
        }
    }

    #[test]
    fn a_program_gets_as_many_bytes_as_it_asks_for() {
        let mut console = Console::new();
        console.second_settings(0x1000, 2, 2, false);
        assert_eq!(console.read32(0x1000), 0x0102);
        console.write32(0x1000, 0x0302);
        console.second_settings(0x1000, 100, 3, true);
        assert_eq!(console.kernel.settings.second, 0x0202_0000);
    }
}
