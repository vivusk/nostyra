//! RTC-4513: the clock chip next to the SPC7110 in Tengai Makyou Zero.

use crate::chips::calendar::{host_time, DateTime};
use crate::state_codec::state_fields;

const REGISTERS: usize = 16;
/// Control register bits.
const HOLD: u8 = 1;
const STOPPED: u8 = 3;
const HOURS_24: u8 = 4;

#[derive(Default)]
pub struct Rtc4513 {
    enabled: bool,
    /// 0 waits for the command, 1 for the register number, 2 transfers digits.
    stage: u8,
    index: u8,
    /// What the battery keeps: the digit registers, then the host time when they were
    /// last brought up to date (0: a new clock).
    pub battery: [u8; REGISTERS + 8],
}

state_fields!(Rtc4513: enabled, stage, index, battery);

impl Rtc4513 {
    /// `register` counts from $4840.
    pub fn read(&mut self, register: u16) -> u8 {
        match register {
            0 => u8::from(self.enabled),
            1 if self.enabled && self.stage == 2 => {
                self.update();
                let digit = self.battery[usize::from(self.index)];
                self.index = (self.index + 1) & 15;
                digit
            }
            2 => 0x80,
            _ => 0,
        }
    }

    pub fn write(&mut self, register: u16, value: u8) {
        match register {
            0 => {
                self.enabled = value & 1 != 0;
                self.stage = 0;
                self.update();
            }
            1 if self.enabled => match self.stage {
                0 => {
                    if matches!(value, 0x03 | 0x0C) {
                        (self.stage, self.index) = (1, 0);
                    }
                }
                1 => (self.stage, self.index) = (2, value & 15),
                _ => {
                    self.update();
                    self.battery[usize::from(self.index)] = value & 15;
                    self.index = (self.index + 1) & 15;
                }
            },
            _ => {}
        }
    }

    fn updated(&self) -> i64 {
        let mut bytes = [0; 8];
        bytes.copy_from_slice(&self.battery[REGISTERS..]);
        i64::from_le_bytes(bytes)
    }

    /// Advances the digits by the time that has passed.
    fn update(&mut self) {
        let (now, updated) = (host_time(), self.updated());
        let stopped = self.battery[15] & STOPPED != 0;
        if !stopped && self.battery[13] & HOLD != 0 {
            return; // the digits catch up when the hold ends
        }
        self.battery[REGISTERS..].copy_from_slice(&now.to_le_bytes());
        if updated == 0 {
            self.set_time(DateTime::from_seconds(now));
        } else if !stopped && now > updated {
            let elapsed = now - updated.max(0);
            self.set_time(DateTime::from_seconds(self.time().to_seconds() + elapsed));
        }
    }

    fn pair(&self, at: usize, tens: u8) -> u8 {
        (self.battery[at] & 15) + (self.battery[at + 1] & tens) * 10
    }

    fn time(&self) -> DateTime {
        let year = self.pair(10, 15);
        let hour = if self.battery[15] & HOURS_24 != 0 {
            self.pair(4, 3)
        } else {
            // Twelve-hour time: bit 2 of the tens says "after noon".
            self.pair(4, 1) % 12 + (self.battery[5] >> 2 & 1) * 12
        };
        DateTime {
            year: i64::from(year) + if year >= 90 { 1900 } else { 2000 },
            month: self.pair(8, 1),
            day: self.pair(6, 3).max(1),
            hour,
            minute: self.pair(2, 7),
            second: self.pair(0, 7),
        }
    }

    fn set_time(&mut self, time: DateTime) {
        let (hour, noon) = if self.battery[15] & HOURS_24 != 0 {
            (time.hour, 0)
        } else {
            ((time.hour + 11) % 12 + 1, time.hour / 12 * 4)
        };
        let year = time.year.rem_euclid(100) as u8;
        let fields = [time.second, time.minute, hour, time.day, time.month, year];
        for (digits, value) in self.battery.as_chunks_mut::<2>().0.iter_mut().zip(fields) {
            (digits[0], digits[1]) = (value % 10, value / 10);
        }
        self.battery[5] |= noon;
        self.battery[12] = time.weekday();
    }
}
