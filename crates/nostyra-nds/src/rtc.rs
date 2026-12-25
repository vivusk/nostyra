//! The clock chip: three wires, bytes with the lowest bit first.
//!
//! It shows the time of the computer, or counts the machine's own time from the year 2000
//! where there is no computer clock to ask. The state never holds the computer's time, only by
//! how much a program has moved the clock. If it is made while the chip answers, the answer is
//! worked out anew after loading.

use nostyra_core_kit::state_fields;

/// Cycles in a second.
const SECOND: u64 = 67_027_964;
const DAY: u64 = 24 * 60 * 60;
/// Two digits for the year: after this time all begins again.
const CENTURY: u64 = 36_525 * DAY;
/// 1 January 2000 in seconds since 1970.
const YEAR_2000: i64 = 946_684_800;

const DATA: u16 = 1;
const CLOCK: u16 = 2;
const SELECT: u16 = 4;
const DATA_IS_OUTPUT: u16 = 0x10;

#[derive(Clone, PartialEq, Debug)]
pub struct Rtc {
    /// The register as last written.
    lines: u16,
    /// Bits of the current byte, and how many.
    byte: u8,
    bits: u8,
    /// Bytes since the chip was selected, the command included.
    received: u8,
    command: u8,
    /// Not saved: it may be the computer's time.
    answer: [u8; 7],
    /// It got lost with a state.
    is_answer_lost: bool,
    /// When the program asked, in the machine's own time.
    asked_at: u64,
    /// What the program has sent of a new date.
    given: [u8; 7],
    status: [u8; 2],
    alarms: [[u8; 3]; 2],
    adjustment: u8,
    free: u8,
    /// Seconds by which a program has set the clock forwards, less than a century.
    ahead: u64,
    /// The computer's clock, in seconds since 2000, at the beginning of the frame. Not saved.
    host: Option<u64>,
}

state_fields!(Rtc: lines, byte, bits, received, command, asked_at, given, status, alarms,
    adjustment, free, ahead);

fn decimal(value: u64) -> u8 {
    (((value / 10) << 4) | (value % 10)) as u8
}

fn from_decimal(value: u8) -> u64 {
    u64::from(value >> 4) * 10 + u64::from(value & 15)
}

/// Days in a year of this century.
fn days_of_year(year: u64) -> u64 {
    if year.is_multiple_of(4) {
        366
    } else {
        365
    }
}

fn days_of_month(year: u64, month: u64) -> u64 {
    match month {
        2 => days_of_year(year) - 337,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Rtc {
    pub fn new() -> Self {
        Self {
            lines: 0,
            byte: 0,
            bits: 0,
            received: 0,
            command: 0,
            answer: [0; 7],
            is_answer_lost: false,
            asked_at: 0,
            given: [0; 7],
            status: [2, 0],
            alarms: [[0; 3]; 2],
            adjustment: 0,
            free: 0,
            ahead: 0,
            host: None,
        }
    }

    pub fn repair(&mut self) {
        self.ahead %= CENTURY;
        self.bits &= 7;
        self.received = self.received.min(8);
        self.is_answer_lost = true;
    }

    /// `now` in seconds since 1970, local time.
    pub fn set_host_time(&mut self, now: Option<i64>) {
        self.host = now.map(|now| (now - YEAR_2000).rem_euclid(CENTURY as i64) as u64);
    }

    /// Seconds since 2000, before a program moved the clock.
    fn unmoved(&self, now: u64) -> u64 {
        self.host.unwrap_or(now / SECOND) % CENTURY
    }

    pub fn read(&self) -> u16 {
        self.lines
    }

    pub fn write(&mut self, value: u16, now: u64) {
        let old = self.lines;
        // What the chip sends stays until it sends something else.
        let sent = if value & DATA_IS_OUTPUT != 0 {
            value & DATA
        } else {
            old & DATA
        };
        self.lines = value & !DATA | sent;
        if value & SELECT == 0 {
            (self.answer, self.is_answer_lost) = ([0; 7], false);
            (self.asked_at, self.given) = (0, [0; 7]);
            return;
        }
        if old & SELECT == 0 {
            (self.bits, self.received, self.byte) = (0, 0, 0);
            return;
        }
        // The chip takes a bit when the clock rises, and gives one when it falls.
        if value & CLOCK != 0 && old & CLOCK == 0 && value & DATA_IS_OUTPUT != 0 {
            self.byte |= ((value & DATA) as u8) << self.bits;
            self.bits += 1;
            if self.bits == 8 {
                let byte = self.byte;
                (self.bits, self.byte) = (0, 0);
                self.take(byte, now);
            }
        } else if value & CLOCK == 0 && old & CLOCK != 0 && value & DATA_IS_OUTPUT == 0 {
            if std::mem::take(&mut self.is_answer_lost) {
                self.answer = self.answer_to_command();
            }
            let at = usize::from(self.received.saturating_sub(1)) % 7;
            let bit = self.answer[at] >> self.bits & 1;
            self.lines = self.lines & !DATA | u16::from(bit);
            self.bits += 1;
            if self.bits == 8 {
                self.bits = 0;
                self.received = (self.received + 1).min(8);
            }
        }
    }

    fn take(&mut self, byte: u8, now: u64) {
        if self.received == 0 {
            // Either end may come first; the fixed bits show which one did.
            self.command = if byte & 15 == 6 {
                byte
            } else {
                byte.reverse_bits()
            };
            self.received = 1;
            self.asked_at = now;
            self.answer = self.answer_to_command();
            self.is_answer_lost = false;
            return;
        }
        let at = usize::from(self.received - 1);
        self.received = (self.received + 1).min(8);
        if self.command & 0x80 != 0 {
            return;
        }
        match self.command >> 4 & 7 {
            0 => {
                self.status[0] = byte & 0x0E;
                if byte & 1 != 0 {
                    (self.status, self.alarms) = ([0; 2], [[0; 3]; 2]);
                }
            }
            4 => self.status[1] = byte,
            register @ (2 | 6) => {
                let first = if register == 2 { 0 } else { 4 };
                if first + at < 7 {
                    self.given[first + at] = byte;
                }
                if first + at == 6 {
                    let mut date = self.date(now);
                    date[first..].copy_from_slice(&self.given[first..]);
                    self.set_date(date, now);
                }
            }
            1 if self.status[1] & 4 == 0 => self.alarms[0][2] = byte,
            1 if at < 3 => self.alarms[0][at] = byte,
            5 if at < 3 => self.alarms[1][at] = byte,
            3 => self.adjustment = byte,
            7 => self.free = byte,
            _ => {}
        }
    }

    /// What the chip answers to the last command, if that asks for something.
    fn answer_to_command(&self) -> [u8; 7] {
        if self.received == 0 || self.command & 0x80 == 0 {
            return [0; 7];
        }
        let three = |[a, b, c]: [u8; 3]| [a, b, c, 0, 0, 0, 0];
        match self.command >> 4 & 7 {
            0 => [self.status[0]; 7],
            4 => [self.status[1]; 7],
            2 => self.date(self.asked_at),
            6 => {
                let mut date = self.date(self.asked_at);
                date.rotate_left(4);
                date
            }
            1 if self.status[1] & 4 == 0 => [self.alarms[0][2]; 7],
            1 => three(self.alarms[0]),
            5 => three(self.alarms[1]),
            3 => [self.adjustment; 7],
            _ => [self.free; 7],
        }
    }

    /// Year, month, day, day of the week, hour, minute, second.
    fn date(&self, now: u64) -> [u8; 7] {
        let time = (self.unmoved(now) + self.ahead) % CENTURY;
        let (mut days, seconds) = (time / DAY, time % DAY);
        // 1 January 2000 was a Saturday; 0 stands for Sunday.
        let weekday = (days + 6) % 7;
        let mut year = 0;
        while days >= days_of_year(year) {
            days -= days_of_year(year);
            year += 1;
        }
        let mut month = 1;
        while days >= days_of_month(year, month) {
            days -= days_of_month(year, month);
            month += 1;
        }
        let hour = seconds / 3600;
        let afternoon = u8::from(hour >= 12) << 6;
        let shown = if self.status[0] & 2 != 0 {
            hour
        } else {
            hour % 12
        };
        [
            decimal(year % 100),
            decimal(month),
            decimal(days + 1),
            weekday as u8,
            decimal(shown) | afternoon,
            decimal(seconds / 60 % 60),
            decimal(seconds % 60),
        ]
    }

    fn set_date(&mut self, date: [u8; 7], now: u64) {
        let [year, month, day, _, hour, minute, second] = date;
        let year = from_decimal(year) % 100;
        let month = from_decimal(month & 0x1F).clamp(1, 12);
        let mut days = (from_decimal(day & 0x3F).max(1) - 1) % 31;
        days += (0..year).map(days_of_year).sum::<u64>();
        days += (1..month).map(|m| days_of_month(year, m)).sum::<u64>();
        let mut hours = from_decimal(hour & 0x3F);
        if self.status[0] & 2 == 0 && hour & 0x40 != 0 {
            hours += 12;
        }
        let time = days * DAY
            + hours % 24 * 3600
            + from_decimal(minute & 0x7F) % 60 * 60
            + from_decimal(second & 0x7F) % 60;
        self.ahead = (time + CENTURY - self.unmoved(now)) % CENTURY;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(rtc: &mut Rtc, byte: u8) {
        for bit in 0..8 {
            let data = u16::from(byte >> bit & 1);
            rtc.write(0x74 | data, 0);
            rtc.write(0x76 | data, 0);
        }
    }

    fn receive(rtc: &mut Rtc) -> u8 {
        (0..8).fold(0, |byte, bit| {
            rtc.write(0x64, 0);
            rtc.write(0x66, 0);
            byte | ((rtc.read() & 1) as u8) << bit
        })
    }

    fn select(rtc: &mut Rtc) {
        rtc.write(0x72, 0);
        rtc.write(0x76, 0);
    }

    #[test]
    fn it_shows_the_time_of_the_computer() {
        let mut rtc = Rtc::new();
        let mut shown = |host| {
            rtc.set_host_time(host);
            select(&mut rtc);
            send(&mut rtc, 0xA6);
            [0; 7].map(|_: u8| receive(&mut rtc))
        };
        // 29 February 2024, a Thursday, 13:05:09.
        let date = shown(Some(1_709_211_909));
        assert_eq!(date, [0x24, 0x02, 0x29, 0x04, 0x53, 0x05, 0x09]);
        assert_eq!(shown(None), [0, 1, 1, 6, 0, 0, 0]);
    }

    #[test]
    fn a_date_comes_back_as_it_was_set() {
        let mut rtc = Rtc::new();
        let date = [0x24, 0x02, 0x29, 0x04, 0x63, 0x59, 0x58];
        select(&mut rtc);
        send(&mut rtc, 0x26);
        date.iter().for_each(|&byte| send(&mut rtc, byte));
        select(&mut rtc);
        send(&mut rtc, 0xA6);
        assert_eq!([0; 7].map(|_: u8| receive(&mut rtc)), date);
        select(&mut rtc);
        send(&mut rtc, 0xE6);
        assert_eq!([0; 3].map(|_: u8| receive(&mut rtc)), [0x63, 0x59, 0x58]);
    }
}
