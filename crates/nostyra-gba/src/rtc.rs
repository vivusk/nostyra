//! The cartridge's clock chip (Seiko S-3511A) and the four pins it hangs on.
//!
//! The clock shows the computer's local time and nothing else, as in mGBA: there it is not
//! part of the `.srm` file either, so games find the same time in both cores.

use nostyra_core_kit::state_fields;

use crate::console::Console;
use crate::memory::ROM;

const CLOCK: u8 = 1;
const DATA: u8 = 2;
const SELECT: u8 = 4;

/// Status bits: 24 hours a day.
const FULL_DAY: u8 = 0x40;

/// 2000-01-01 in seconds since 1970, the chip's first moment.
const YEAR_2000: i64 = 946_684_800;
const DAY: i64 = 86_400;

/// The pins at 0x80000C4 and what is behind them.
pub struct Gpio {
    pub has_clock: bool,
    /// The data pins as the program set them.
    pins: u8,
    /// Which pins the program drives.
    outputs: u8,
    readable: bool,
    pub clock: Rtc,
}

state_fields!(Gpio: pins, outputs, readable, clock);

pub struct Rtc {
    /// Local time in seconds since 1970, and clocks since then where there is no computer
    /// clock to ask.
    seconds: i64,
    frames: u32,
    status: u8,
    /// Pins at the last look.
    old: u8,
    /// The bit on the data pin.
    output: bool,
    /// Bits of the command and of the data moved so far.
    command_bits: u8,
    data_bits: u8,
    command: u8,
    buffer: [u8; 7],
}

state_fields!(Rtc: seconds, frames, status, old, output, command_bits, data_bits, command, buffer);

impl Gpio {
    pub fn new(has_clock: bool) -> Self {
        Self {
            has_clock,
            pins: 0,
            outputs: 0,
            readable: false,
            clock: Rtc {
                seconds: YEAR_2000,
                frames: 0,
                status: FULL_DAY,
                old: 0,
                output: false,
                command_bits: 0,
                data_bits: 0,
                command: 0,
                buffer: [0; 7],
            },
        }
    }

    pub fn reset(&mut self) {
        let (seconds, frames, status) = (self.clock.seconds, self.clock.frames, self.clock.status);
        *self = Self::new(self.has_clock);
        (self.clock.seconds, self.clock.frames, self.clock.status) = (seconds, frames, status);
    }
}

fn to_bcd(value: i64) -> u8 {
    (((value / 10) << 4) | (value % 10)) as u8
}

/// Year, month and day of a day since 1970 (the usual conversion with years that begin in
/// March).
fn date(days: i64) -> [i64; 3] {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = (shifted_month + 2) % 12 + 1;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    [year, month, day]
}

impl Rtc {
    /// Called once a frame. Without a computer clock, frames are counted.
    pub fn set_time(&mut self, now: Option<i64>) {
        if let Some(now) = now {
            self.seconds = now;
            return;
        }
        self.frames += crate::ppu::FRAME as u32;
        self.seconds += i64::from(self.frames / crate::console::CLOCK_RATE);
        self.frames %= crate::console::CLOCK_RATE;
    }

    /// Year, month, day, weekday, hour, minute, second as the chip has them.
    fn now(&self) -> [u8; 7] {
        let (days, rest) = (self.seconds.div_euclid(DAY), self.seconds.rem_euclid(DAY));
        let [year, month, day] = date(days);
        let hour = rest / 3600;
        let shown = if self.status & FULL_DAY != 0 {
            hour
        } else {
            hour % 12
        };
        let afternoon = if hour >= 12 { 0x80 } else { 0 };
        [
            to_bcd(year.rem_euclid(100)),
            to_bcd(month),
            to_bcd(day),
            (days + 4).rem_euclid(7) as u8,
            to_bcd(shown) | afternoon,
            to_bcd(rest / 60 % 60),
            to_bcd(rest % 60),
        ]
    }

    fn reads(&self) -> bool {
        self.command & 1 != 0
    }

    /// Bytes that belong to the command.
    fn length(&self) -> u8 {
        match self.command >> 1 & 7 {
            1 => 1,
            2 => 7,
            3 => 3,
            _ => 0,
        }
    }

    /// The pins changed.
    fn update(&mut self, pins: u8) {
        let changed = pins ^ self.old;
        self.old = pins;
        if pins & SELECT == 0 || changed & SELECT != 0 {
            (self.command_bits, self.data_bits) = (0, 0);
            return;
        }
        if changed & CLOCK == 0 {
            return;
        }
        let rises = pins & CLOCK != 0;
        let bit = u8::from(pins & DATA != 0);
        if self.command_bits < 8 {
            if rises {
                self.command = self.command << 1 | bit;
                self.command_bits += 1;
                if self.command_bits == 8 {
                    self.begin();
                }
            }
            return;
        }
        let (byte, place) = (self.data_bits / 8, self.data_bits % 8);
        if byte >= self.length() {
            return;
        }
        let byte = usize::from(byte);
        if self.reads() && !rises {
            // The next bit appears when the clock falls.
            self.output = self.buffer[byte] >> place & 1 != 0;
            self.data_bits += 1;
        } else if !self.reads() && rises {
            self.buffer[byte] = self.buffer[byte] & !(1 << place) | bit << place;
            self.data_bits += 1;
            if self.data_bits == 8 * self.length() && self.command >> 1 & 7 == 1 {
                self.status = self.buffer[0] & 0x6A;
            }
        }
    }

    fn begin(&mut self) {
        self.data_bits = 0;
        if self.command >> 4 != 6 {
            // Not for this chip: the bits may come in the other order.
            self.command = self.command.reverse_bits();
        }
        self.buffer = [0; 7];
        match self.command >> 1 & 7 {
            0 => self.status = 0,
            1 if self.reads() => self.buffer[0] = self.status,
            2 if self.reads() => self.buffer = self.now(),
            3 if self.reads() => {
                let [.., hour, minute, second] = self.now();
                self.buffer[..3].copy_from_slice(&[hour, minute, second]);
            }
            // Setting the time is accepted and has no effect.
            _ => {}
        }
    }

    pub fn repair(&mut self) {
        self.command_bits = self.command_bits.min(8);
        self.data_bits = self.data_bits.min(56);
        self.frames %= crate::console::CLOCK_RATE;
        self.seconds = self.seconds.clamp(0, 1 << 40);
    }
}

impl Console {
    pub(crate) fn write_gpio(&mut self, register: u32, value: u16) {
        let gpio = &mut self.gpio;
        if !gpio.has_clock {
            return;
        }
        match register {
            0xC4 => gpio.pins = value as u8 & 0xF,
            0xC6 => gpio.outputs = value as u8 & 0xF,
            _ => gpio.readable = value & 1 != 0,
        }
        let driven = gpio.pins & gpio.outputs;
        gpio.clock.update(driven);
        self.show_gpio();
    }

    /// Puts what the program would read into the cartridge's memory, where normal reads
    /// find it.
    pub(crate) fn show_gpio(&mut self) {
        let gpio = &self.gpio;
        if !gpio.has_clock {
            return;
        }
        let input = if gpio.clock.output { DATA } else { 0 };
        let data = gpio.pins & gpio.outputs | input & !gpio.outputs;
        let shown = if gpio.readable {
            [data, 0, gpio.outputs, 0, 1, 0]
        } else {
            [0; 6]
        };
        if let Some(place) = self.memory.get_mut(ROM + 0xC4..ROM + 0xCA) {
            place.copy_from_slice(&shown);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        assert_eq!(date(0), [1970, 1, 1]);
        assert_eq!(date(YEAR_2000 / DAY), [2000, 1, 1]);
        assert_eq!(date(19_782), [2024, 2, 29]);
        assert_eq!(date(20_811), [2026, 12, 24]);
        let mut clock = Gpio::new(true).clock;
        clock.set_time(Some(20_811 * DAY + 13 * 3600 + 5 * 60 + 9));
        assert_eq!(clock.now(), [0x26, 0x12, 0x24, 4, 0x93, 0x05, 0x09]);
    }

    /// As the games' library does it: commands from the top bit on, data from the lowest.
    #[test]
    fn answers_like_the_chip() {
        let mut clock = Gpio::new(true).clock;
        clock.set_time(Some(20_811 * DAY + 3 * 3600));
        clock.update(CLOCK);
        clock.update(CLOCK | SELECT);
        for i in 0..8 {
            let bit = (0x65u8 >> (7 - i) & 1) * DATA;
            clock.update(SELECT | bit);
            clock.update(SELECT | bit | CLOCK);
        }
        let mut bytes = [0u8; 7];
        for byte in &mut bytes {
            for i in 0..8 {
                clock.update(SELECT);
                clock.update(SELECT | CLOCK);
                *byte |= u8::from(clock.output) << i;
            }
        }
        assert_eq!(bytes, [0x26, 0x12, 0x24, 4, 0x03, 0, 0]);
    }
}
