//! The clock in the console, which goes on with the machine's own time.

use crate::state::codec::{Codec, Kept};

/// Cycles in a second.
const SECOND: u64 = 36_864_000;

/// Seconds from 1970 to the start of 2025.
const START: i64 = 1_735_689_600;

/// What it showed when the console was switched on, in seconds since 1970.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Clock(pub i64);

impl Kept for Clock {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        self.0.sync(codec);
    }
}

impl Default for Clock {
    fn default() -> Self {
        Self(START)
    }
}

fn two_digits(value: i64) -> u8 {
    (value / 10 % 10 * 16 + value % 10) as u8
}

impl Clock {
    /// As the drive tells it: 0 (a bit for each fault), second, minute, hour, 0, day, month, year.
    pub fn at(self, cycles: u64) -> [u8; 8] {
        let now = self.0.max(0) + (cycles / SECOND) as i64;
        let (mut day, time) = (now / 86400, now % 86400);
        let is_leap = |year: i64| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let mut year = 1970;
        while day >= 365 + i64::from(is_leap(year)) {
            day -= 365 + i64::from(is_leap(year));
            year += 1;
        }
        let february = 28 + i64::from(is_leap(year));
        let lengths = [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
        let mut month = 0;
        while day >= lengths[month] {
            day -= lengths[month];
            month += 1;
        }
        let [second, minute, hour] = [time % 60, time / 60 % 60, time / 3600].map(two_digits);
        let [day, month, year] = [day + 1, month as i64 + 1, year].map(two_digits);
        [0, second, minute, hour, 0, day, month, year]
    }

    /// As memory cards have it: 0, second, minute, hour, day, month, and all of the year.
    pub fn for_cards(self, cycles: u64) -> [u8; 8] {
        let number = |digits: u8| digits / 16 * 10 + digits % 16;
        let [_, second, minute, hour, _, day, month, year] = self.at(cycles).map(number);
        let [low, high] = (2000 + u16::from(year)).to_le_bytes();
        [0, second, minute, hour, day, month, low, high]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_date() {
        let clock = Clock::default();
        assert_eq!(clock.at(0), [0, 0, 0, 0, 0, 1, 1, 0x25]);
        // The end of February in a leap year.
        let clock = Clock(1_709_251_199);
        assert_eq!(clock.at(0), [0, 0x59, 0x59, 0x23, 0, 0x29, 2, 0x24]);
        assert_eq!(clock.at(SECOND), [0, 0, 0, 0, 0, 1, 3, 0x24]);
        assert_eq!(clock.for_cards(0), [0, 59, 59, 23, 29, 2, 0xE8, 7]);
    }
}
