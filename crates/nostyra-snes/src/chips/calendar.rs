//! Wall-clock time for cartridges with a real-time clock.

use std::sync::atomic::{AtomicI64, Ordering};

/// Seconds since 1970 in the user's time zone, given by the frontend layer.
static HOST_TIME: AtomicI64 = AtomicI64::new(0);

/// Tells the clocks the current local time. Kept outside the emulation so that a run with
/// a fixed time is reproducible.
pub fn set_host_time(seconds: i64) {
    HOST_TIME.store(seconds, Ordering::Relaxed);
}

pub fn host_time() -> i64 {
    HOST_TIME.load(Ordering::Relaxed)
}

/// A date and time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateTime {
    pub year: i64,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

const SECONDS_PER_DAY: i64 = 86_400;
/// Days from 0000-03-01 to 1970-01-01; years counted from March end with the leap day.
const EPOCH: i64 = 719_468;
const DAYS_PER_ERA: i64 = 146_097;

impl DateTime {
    pub fn from_seconds(seconds: i64) -> Self {
        let days = seconds.div_euclid(SECONDS_PER_DAY) + EPOCH;
        let time = seconds.rem_euclid(SECONDS_PER_DAY);
        let (era, day) = (days.div_euclid(DAYS_PER_ERA), days.rem_euclid(DAYS_PER_ERA));
        let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
        let day_of_year = day - (365 * year + year / 4 - year / 100);
        let month = (5 * day_of_year + 2) / 153;
        let calendar_month = if month < 10 { month + 3 } else { month - 9 };
        Self {
            year: year + era * 400 + i64::from(calendar_month <= 2),
            month: calendar_month as u8,
            day: (day_of_year - (153 * month + 2) / 5 + 1) as u8,
            hour: (time / 3600) as u8,
            minute: (time / 60 % 60) as u8,
            second: (time % 60) as u8,
        }
    }

    pub fn to_seconds(self) -> i64 {
        let month = i64::from(self.month.clamp(1, 12));
        let year = self.year - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(self.day) - 1;
        let day = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        (era * DAYS_PER_ERA + day - EPOCH) * SECONDS_PER_DAY
            + i64::from(self.hour) * 3600
            + i64::from(self.minute) * 60
            + i64::from(self.second)
    }

    /// 0 is Sunday.
    pub fn weekday(self) -> u8 {
        (self.to_seconds().div_euclid(SECONDS_PER_DAY) + 4).rem_euclid(7) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_dates_both_ways() {
        let leap_day = DateTime {
            year: 2000,
            month: 2,
            day: 29,
            hour: 23,
            minute: 59,
            second: 58,
        };
        assert_eq!(leap_day.to_seconds(), 951_868_798);
        assert_eq!(leap_day.weekday(), 2);
        for seconds in (-3_000_000_000..5_000_000_000).step_by(98_765_431) {
            assert_eq!(DateTime::from_seconds(seconds).to_seconds(), seconds);
        }
    }
}
