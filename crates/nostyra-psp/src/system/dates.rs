//! The calendar. A tick is a microsecond since the start of year 1. The console has no time
//! zone: its clock shows the time of the player. Odd cases are those of PPSSPP.

use super::errors;
use super::utility::seconds;
use crate::clock::MICROSECOND;
use crate::console::Console;

const SECOND: u64 = 1_000_000;
const DAY: u64 = 86_400;
/// Days from year 1 to 1970, and to 1601.
const TO_1970: u64 = 719_162;
const TO_1601: u64 = 584_388;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// Days from the start of year 1 to a day. The month and the day may be too large or too small.
fn days_to(year: i64, month: i64, day: i64) -> i64 {
    // Years begin in March, so that a leap day is the last day of its year.
    let months = year * 12 + month - 3;
    let (year, month) = (months.div_euclid(12), months.rem_euclid(12));
    let leaps = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    365 * year + leaps + (153 * month + 2) / 5 + day - 1 - 306
}

/// Year, month and day, from days since the start of year 1.
fn day_at(days: u64) -> [u64; 3] {
    let days = days + 306;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    [year + era * 400 + u64::from(month <= 2), month, date]
}

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && year % 100 != 0 || year % 400 == 0
}

fn days_in(year: i64, month: i64) -> i64 {
    match month {
        2 => 28 + i64::from(is_leap(year)),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// A date as programs have it: year, month, day, hour, minute and second as shorts, then
/// microseconds.
#[derive(Clone, Copy)]
struct Date {
    parts: [u16; 6],
    microseconds: u32,
}

impl Date {
    fn of(tick: u64) -> Self {
        let seconds = tick / SECOND;
        let [year, month, day] = day_at(seconds / DAY);
        let rest = seconds % DAY;
        let parts = [year, month, day, rest / 3600, rest / 60 % 60, rest % 60];
        Self {
            parts: parts.map(|part| part as u16),
            microseconds: (tick % SECOND) as u32,
        }
    }

    fn from(bytes: &[u8]) -> Self {
        let part = |i: usize| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]);
        Self {
            parts: std::array::from_fn(part),
            microseconds: u32::from_le_bytes(std::array::from_fn(|i| bytes[12 + i])),
        }
    }

    fn bytes(self) -> [u8; 16] {
        let mut bytes = [0; 16];
        for (to, value) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(self.parts) {
            *to = value.to_le_bytes();
        }
        bytes[12..].copy_from_slice(&self.microseconds.to_le_bytes());
        bytes
    }

    fn has_year(self) -> bool {
        (1..=9999).contains(&self.parts[0])
    }

    /// Seconds since the start of year 1.
    fn seconds(self) -> i64 {
        let [year, month, day, hour, minute, second] = self.parts.map(i64::from);
        days_to(year, month, day) * DAY as i64 + hour * 3600 + minute * 60 + second
    }

    /// `None` if its year does not exist.
    fn tick(self) -> Option<u64> {
        let tick = self.seconds() * SECOND as i64 + i64::from(self.microseconds);
        u64::try_from(tick).ok().filter(|_| self.has_year())
    }

    /// The first part that does not exist, from 1 on, or 0.
    fn wrong(self) -> u32 {
        let [year, month, day, hour, minute, second] = self.parts;
        let days = days_in(year.into(), month.into());
        let is_right = [
            self.has_year(),
            (1..=12).contains(&month),
            (1..=days).contains(&day.into()),
            hour < 24,
            minute < 60,
            second < 60,
            u64::from(self.microseconds) < SECOND,
        ];
        let wrong = is_right.iter().position(|is_right| !is_right);
        wrong.map_or(0, |place| place as u32 + 1)
    }
}

/// The date of so many seconds since 1970.
pub fn date(seconds: u64, microseconds: u32) -> [u8; 16] {
    let tick = (TO_1970 * DAY + seconds) * SECOND;
    Date::of(tick + u64::from(microseconds)).bytes()
}

impl Console {
    fn tick(&self) -> u64 {
        let rest = self.clock / MICROSECOND % SECOND;
        (TO_1970 * DAY + seconds(self)) * SECOND + rest
    }

    fn date_in(&mut self, argument: usize) -> Date {
        Date::from(&self.read_bytes(self.a(argument), 16))
    }

    fn write_date(&mut self, to: u32, tick: u64) {
        self.write_bytes(to, &Date::of(tick).bytes());
    }

    /// Changes the tick that the second argument points to, and writes it where the first does.
    fn change_tick(&mut self, change: impl Fn(u64) -> Option<u64>) -> u32 {
        let (to, from) = (self.a(0), self.a(1));
        if let Some(tick) = change(self.read_long(from)) {
            self.write_long(to, tick);
        }
        0
    }

    /// Adds as many of these to a tick as the third argument says.
    fn add_long(&mut self, unit: u64) -> u32 {
        let count = u64::from(self.a(2)) | u64::from(self.a(3)) << 32;
        self.change_tick(|tick| Some(tick.wrapping_add(count.wrapping_mul(unit))))
    }

    fn add(&mut self, unit: u64) -> u32 {
        let count = i64::from(self.a(2) as i32) as u64;
        self.change_tick(|tick| Some(tick.wrapping_add(count.wrapping_mul(unit))))
    }

    fn add_months(&mut self, unit: i64) -> u32 {
        let count = i64::from(self.a(2) as i32) * unit;
        self.change_tick(|tick| {
            // The 31st of a shorter month is in the next one.
            let mut date = Date::of(tick);
            let months = i64::from(date.parts[0]) * 12 + i64::from(date.parts[1]) - 1 + count;
            let (year, month) = (months.div_euclid(12), months.rem_euclid(12) + 1);
            date.parts[0] = u16::try_from(year).unwrap_or(0);
            date.parts[1] = month as u16;
            // Only the 29th stays in a February that does not have it.
            if (month, date.parts[2], is_leap(year)) == (2, 29, false) {
                date.parts[2] = 28;
            }
            date.tick()
        })
    }

    fn write_text(&mut self, to: u32, text: &str) -> u32 {
        let bytes: Vec<u8> = text.bytes().chain([0]).collect();
        self.write_bytes(to, &bytes);
        0
    }
}

pub fn current_tick(c: &mut Console) -> u32 {
    c.write_long(c.a(0), c.tick());
    0
}

pub fn tick_resolution(_: &mut Console) -> u32 {
    SECOND as u32
}

/// The time without a time zone, and with the one that the program names, in minutes.
pub fn current_date(c: &mut Console) -> u32 {
    let shift = i64::from(c.a(1) as i32) * 60 * SECOND as i64;
    c.write_date(c.a(0), c.tick().saturating_add_signed(shift));
    0
}

pub fn current_local_date(c: &mut Console) -> u32 {
    c.write_date(c.a(0), c.tick());
    0
}

/// Nobody has set the clock since the console was turned on.
pub fn first_tick(c: &mut Console) -> u32 {
    let tick = c.tick() - c.clock / MICROSECOND;
    c.write_long(c.a(0), tick);
    0
}

/// How long the console has been in use.
pub fn used_time(c: &mut Console) -> u32 {
    super::files::long(c, c.clock / MICROSECOND)
}

pub fn same_tick(c: &mut Console) -> u32 {
    let tick = c.read_long(c.a(0));
    c.write_long(c.a(1), tick);
    0
}

pub fn check(c: &mut Console) -> u32 {
    c.date_in(0).wrong().wrapping_neg()
}

pub fn to_tick(c: &mut Console) -> u32 {
    let Some(tick) = c.date_in(0).tick() else {
        return errors::ILLEGAL_DATE;
    };
    c.write_long(c.a(1), tick);
    0
}

pub fn from_tick(c: &mut Console) -> u32 {
    let tick = c.read_long(c.a(1));
    c.write_date(c.a(0), tick);
    0
}

pub fn compare(c: &mut Console) -> u32 {
    let [a, b] = [0, 1].map(|i| c.read_long(c.a(i)));
    a.cmp(&b) as i32 as u32
}

pub fn is_leap_year(c: &mut Console) -> u32 {
    is_leap(i64::from(c.a(0) as i32)).into()
}

pub fn days_in_month(c: &mut Console) -> u32 {
    let (year, month) = (c.a(0), c.a(1));
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
        return errors::ILLEGAL_DATE_ARGUMENT;
    }
    days_in(year.into(), month.into()) as u32
}

/// From Sunday, which is 0.
pub fn day_of_week(c: &mut Console) -> u32 {
    let [year, month, day] = [0, 1, 2].map(|i| i64::from(c.a(i) as i32));
    (days_to(year, month, day) + 1).rem_euclid(7) as u32
}

pub fn add_ticks(c: &mut Console) -> u32 {
    c.add_long(1)
}

pub fn add_seconds(c: &mut Console) -> u32 {
    c.add_long(SECOND)
}

pub fn add_minutes(c: &mut Console) -> u32 {
    c.add_long(60 * SECOND)
}

pub fn add_hours(c: &mut Console) -> u32 {
    c.add(3600 * SECOND)
}

pub fn add_days(c: &mut Console) -> u32 {
    c.add(DAY * SECOND)
}

pub fn add_weeks(c: &mut Console) -> u32 {
    c.add(7 * DAY * SECOND)
}

pub fn add_months(c: &mut Console) -> u32 {
    c.add_months(1)
}

pub fn add_years(c: &mut Console) -> u32 {
    c.add_months(12)
}

/// Seconds since 1970.
pub fn to_unix(c: &mut Console) -> u32 {
    if c.a(0) == 0 || c.a(1) == 0 {
        return 1;
    }
    let seconds = c.date_in(0).seconds() - (TO_1970 * DAY) as i64;
    c.write_word(c.a(1), seconds as u32);
    0
}

pub fn from_unix(c: &mut Console) -> u32 {
    let seconds = u64::from(c.a(1)) + TO_1970 * DAY;
    c.write_date(c.a(0), seconds * SECOND);
    0
}

/// Date and time of a file in one word, from 1980 to 2107.
pub fn to_dos(c: &mut Console) -> u32 {
    let [year, month, day, hour, minute, second] = c.date_in(0).parts.map(u32::from);
    let to = c.a(1);
    let (value, result) = match year {
        ..1980 => (0, u32::MAX),
        2108.. => (0xFF9F_BF7D, u32::MAX),
        _ => {
            let time = hour << 11 | minute << 5 | second >> 1;
            let date = (year - 1980) << 25 | month << 21 | (day & 31) << 16;
            (date | time, 0)
        }
    };
    c.write_word(to, value);
    result
}

pub fn from_dos(c: &mut Console) -> u32 {
    let (to, value) = (c.a(0), c.a(1));
    let part = |at: u32, mask: u32| (value >> at & mask) as u16;
    let date = Date {
        parts: [
            part(25, 127) + 1980,
            part(21, 15),
            part(16, 31),
            part(11, 31),
            part(5, 63),
            part(0, 31) * 2,
        ],
        microseconds: 0,
    };
    c.write_bytes(to, &date.bytes());
    0
}

/// Tenths of microseconds since 1601.
pub fn to_file_time(c: &mut Console) -> u32 {
    let tick = c.date_in(0).tick();
    let rest = tick.and_then(|tick| tick.checked_sub(TO_1601 * DAY * SECOND));
    c.write_long(c.a(1), rest.map_or(0, |rest| rest.wrapping_mul(10)));
    rest.map_or(errors::ILLEGAL_DATE, |_| 0)
}

pub fn from_file_time(c: &mut Console) -> u32 {
    let time = u64::from(c.a(2)) | u64::from(c.a(3)) << 32;
    c.write_date(c.a(0), time / 10 + TO_1601 * DAY * SECOND);
    0
}

/// The time zone of a text, in minutes.
fn zone(minutes: i32, separator: &str) -> String {
    let sign = if minutes < 0 { '-' } else { '+' };
    let size = minutes.unsigned_abs();
    format!("{sign}{:02}{separator}{:02}", size / 60, size % 60)
}

fn write_mail_date(c: &mut Console, minutes: i32) -> u32 {
    let tick = shifted(c, minutes);
    let [year, month, day, hour, minute, second] = Date::of(tick).parts;
    let weekday = WEEKDAYS[((tick / SECOND / DAY + 1) % 7) as usize];
    let month = MONTHS[usize::from(month - 1)];
    let zone = zone(minutes, "");
    let text =
        format!("{weekday}, {day:02} {month} {year:04} {hour:02}:{minute:02}:{second:02} {zone}");
    c.write_text(c.a(0), &text)
}

fn write_net_date(c: &mut Console, minutes: i32) -> u32 {
    let [year, month, day, hour, minute, second] = Date::of(shifted(c, minutes)).parts;
    let zone = match minutes {
        0 => "Z".to_owned(),
        _ => zone(minutes, ":"),
    };
    let text = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.00{zone}");
    c.write_text(c.a(0), &text)
}

fn shifted(c: &Console, minutes: i32) -> u64 {
    let shift = i64::from(minutes) * 60 * SECOND as i64;
    c.read_long(c.a(1)).saturating_add_signed(shift)
}

pub fn mail_date(c: &mut Console) -> u32 {
    write_mail_date(c, c.a(2) as i32)
}

pub fn local_mail_date(c: &mut Console) -> u32 {
    write_mail_date(c, 0)
}

pub fn net_date(c: &mut Console) -> u32 {
    write_net_date(c, c.a(2) as i32)
}

pub fn local_net_date(c: &mut Console) -> u32 {
    write_net_date(c, 0)
}

/// A number of so many digits at the start of a text, and the rest.
fn number(text: &str, digits: usize) -> Option<(i64, &str)> {
    let (number, rest) = text.split_at_checked(digits)?;
    let is_number = number.bytes().all(|byte| byte.is_ascii_digit());
    Some((number.parse().ok().filter(|_| is_number)?, rest))
}

/// Hours and minutes, and what separates them.
fn clock<'a>(text: &'a str, separator: &str) -> Option<(i64, &'a str)> {
    let (hours, rest) = number(text, 2)?;
    let (minutes, rest) = number(rest.strip_prefix(separator)?, 2)?;
    Some((hours * 60 + minutes, rest))
}

/// The time after a date: a clock with seconds, and a time zone.
fn time_of(text: &str, day: i64, separator: &str) -> Option<u64> {
    let (minutes, rest) = clock(text, ":")?;
    let (seconds, mut rest) = number(rest.strip_prefix(':')?, 2)?;
    let mut fraction = 0;
    if let Some(digits) = rest.strip_prefix('.') {
        let count = digits.bytes().take_while(u8::is_ascii_digit).count();
        let (value, after) = digits.split_at(count);
        let value = value.get(..6).unwrap_or(value);
        fraction = format!("{value:0<6}").parse().ok()?;
        rest = after;
    }
    let rest = rest.trim_start();
    let zone = match rest.as_bytes().first()? {
        b'Z' | b'z' => 0,
        b'+' => clock(&rest[1..], separator)?.0,
        b'-' => -clock(&rest[1..], separator)?.0,
        _ => return None,
    };
    let seconds = (day * 1440 + minutes - zone) * 60 + seconds;
    u64::try_from(seconds * SECOND as i64 + fraction).ok()
}

fn day_of(year: i64, month: i64, day: i64) -> Option<i64> {
    let is_right =
        year > 0 && (1..=12).contains(&month) && (1..=days_in(year, month)).contains(&day);
    is_right.then(|| days_to(year, month, day))
}

/// Reads `2007-03-15T12:34:56+09:00`.
fn parse_net_date(text: &str) -> Option<u64> {
    let (year, rest) = number(text, 4)?;
    let (month, rest) = number(rest.strip_prefix('-')?, 2)?;
    let (day, rest) = number(rest.strip_prefix('-')?, 2)?;
    time_of(
        rest.strip_prefix(['T', 't'])?,
        day_of(year, month, day)?,
        ":",
    )
}

/// Reads `Thu, 15 Mar 2007 12:34:56 +0900`.
fn parse_mail_date(text: &str) -> Option<u64> {
    let (day, rest) = number(text.get(3..)?.strip_prefix(", ")?, 2)?;
    let rest = rest.strip_prefix(' ')?;
    let month = MONTHS.iter().position(|month| rest.starts_with(month))?;
    let (year, rest) = number(rest[3..].strip_prefix(' ')?, 4)?;
    let day = day_of(year, month as i64 + 1, day)?;
    time_of(rest.strip_prefix(' ')?, day, "")
}

pub fn parse(c: &mut Console) -> u32 {
    let text = c.read_text(c.a(1), 64);
    let Some(tick) = parse_net_date(&text).or_else(|| parse_mail_date(&text)) else {
        return u32::MAX;
    };
    c.write_long(c.a(0), tick);
    0
}
