//! S-RTC: a real-time clock behind two registers, read and set digit by digit.

use crate::chips::calendar::{host_time, DateTime};
use crate::state_codec::state_fields;

const DIGITS: usize = 13;
/// Two thousand years in seconds; the clock's calendar covers less.
const LONGEST_OFFSET: i64 = 2000 * 366 * 86_400;
/// Digits the game writes; the weekday follows from the date.
const WRITTEN_DIGITS: u8 = 12;
/// Returned before the first and after the last digit.
const MARK: u8 = 0x0F;

#[derive(Default)]
pub struct Srtc {
    /// What the clock shows minus the host's time in seconds, as the bytes that the
    /// frontend keeps for the battery.
    pub battery: [u8; 8],
    /// Digits latched for reading, or being collected while the game sets the clock.
    digits: [u8; DIGITS],
    /// Next digit plus one; 0 is the mark that starts a read.
    position: u8,
    mode: u8,
}

const READ: u8 = 0;
const COMMAND: u8 = 1;
const WRITE: u8 = 2;

state_fields!(Srtc: battery, digits, position, mode);

impl Srtc {
    pub fn reset(&mut self) {
        (self.mode, self.position) = (READ, 0);
    }

    pub fn read(&mut self, offset: u16) -> Option<u8> {
        if offset != 0x2800 {
            return None;
        }
        if self.mode != READ {
            return Some(0);
        }
        if self.position == 0 {
            self.latch();
            self.position = 1;
            return Some(MARK);
        }
        let digit = self.digits.get(usize::from(self.position) - 1);
        self.position = if digit.is_some() {
            self.position + 1
        } else {
            0
        };
        Some(digit.copied().unwrap_or(MARK))
    }

    pub fn write(&mut self, offset: u16, value: u8) -> bool {
        if offset != 0x2801 {
            return false;
        }
        match (value & 0x0F, self.mode) {
            (0x0D, _) => self.reset(),
            (0x0E, _) => self.mode = COMMAND,
            (0x0F, _) => {}
            (0, COMMAND) => (self.mode, self.position) = (WRITE, 0),
            (4, COMMAND) => {
                self.digits = [0; DIGITS];
                self.reset();
            }
            (digit, WRITE) if self.position < WRITTEN_DIGITS => {
                self.digits[usize::from(self.position)] = digit;
                self.position += 1;
                if self.position == WRITTEN_DIGITS {
                    self.set_clock();
                }
            }
            _ => {}
        }
        true
    }

    fn offset(&self) -> i64 {
        // Bounded, because the bytes may come from a damaged file.
        i64::from_le_bytes(self.battery).clamp(-LONGEST_OFFSET, LONGEST_OFFSET)
    }

    fn latch(&mut self) {
        let now = DateTime::from_seconds(host_time().saturating_add(self.offset()));
        let year = (now.year - 1000).clamp(0, 1599) as u16;
        self.digits = [
            now.second % 10,
            now.second / 10,
            now.minute % 10,
            now.minute / 10,
            now.hour % 10,
            now.hour / 10,
            now.day % 10,
            now.day / 10,
            now.month,
            (year % 10) as u8,
            (year / 10 % 10) as u8,
            (year / 100) as u8,
            now.weekday(),
        ];
    }

    fn set_clock(&mut self) {
        let pair = |at: usize| self.digits[at] + self.digits[at + 1] * 10;
        let time = DateTime {
            year: 1000 + i64::from(pair(9)) + i64::from(self.digits[11]) * 100,
            month: self.digits[8],
            day: pair(6),
            hour: pair(4),
            minute: pair(2),
            second: pair(0),
        };
        self.battery = (time.to_seconds() - host_time()).to_le_bytes();
    }
}
