//! The vibration pack ("Puru Puru Pack", "Jump Pack") in the second slot of a controller, by
//! Sega's "Function Type Specifications FT8". It has one motor, which turns with eight
//! strengths, and 4 to 30 times a second.

use nostyra_core_kit::state_fields;

use crate::bus::CLOCK;

/// One motor, one at a time.
pub const ABILITIES: u32 = 0x0101_0000;
/// About the motor: the first one, at the front, without a direction; its strength can be
/// chosen, and it can go on; the lowest and the highest frequency.
pub const MOTOR: [u8; 4] = [0x10, 0xE0, SLOWEST, FASTEST];
/// Frequencies in half turns a second, less one.
const SLOWEST: u8 = 7;
const FASTEST: u8 = 59;
const STRONGEST: u32 = 7;
/// It never goes on for longer than this, in quarters of a second, less one.
const FIVE_SECONDS: u8 = 19;

/// Bits of the first two bytes of a setting.
const GOES_ON: u8 = 1;
const FADES: u8 = 0x80;
const GROWS: u8 = 8;

pub struct Motor {
    /// What the program has asked for: the motor's number and whether it goes on; strengths
    /// both ways; frequency; turns until the strength changes.
    pub setting: [u8; 4],
    pub longest: u8,
    since: u64,
    until: u64,
}
state_fields!(Motor: setting, longest, since, until);

impl Motor {
    pub fn new() -> Self {
        Self {
            setting: [0x10, 0, 0, 0],
            longest: FIVE_SECONDS,
            since: 0,
            until: 0,
        }
    }

    fn first_strength(&self) -> u32 {
        // Only one way is not 0.
        u32::from(self.setting[1] >> 4 & 7 | self.setting[1] & 7)
    }

    /// How long one strength lasts, and how many follow each other.
    fn steps(&self) -> (u64, u32) {
        let [_, power, frequency, turns] = self.setting;
        let frequency = frequency.clamp(SLOWEST, FASTEST);
        let turn = CLOCK * 2 / (u64::from(frequency) + 1);
        let strength = self.first_strength();
        if power & FADES != 0 {
            (turn * u64::from(turns.max(1)), strength.max(1))
        } else if power & GROWS != 0 {
            (
                turn * u64::from(turns.max(1)),
                (STRONGEST - strength).max(1),
            )
        } else {
            (turn, 1)
        }
    }

    /// Follows a new setting. False if it makes no sense.
    pub fn set(&mut self, setting: [u8; 4], now: u64) -> bool {
        let [control, power, _, turns] = setting;
        let changes = power & (FADES | GROWS);
        let is_wrong = control >> 4 != 1
            || changes == FADES | GROWS
            || changes != 0 && turns == 0
            || power >> 4 & 7 != 0 && power & 7 != 0;
        if is_wrong {
            return false;
        }
        self.setting = setting;
        let (length, count) = self.steps();
        let limit = (u64::from(self.longest) + 1) * CLOCK / 4;
        let whole = length * u64::from(count);
        self.since = now;
        self.until = now
            + if self.first_strength() == 0 {
                0
            } else if control & GOES_ON != 0 {
                limit
            } else {
                whole.min(limit)
            };
        true
    }

    /// From 0 to 7.
    pub fn strength(&self, now: u64) -> u32 {
        if now >= self.until || now < self.since {
            return 0;
        }
        let (length, count) = self.steps();
        let step = ((now - self.since) / length % u64::from(count)) as u32;
        let first = self.first_strength();
        if self.setting[1] & FADES != 0 {
            first.saturating_sub(step)
        } else if self.setting[1] & GROWS != 0 {
            (first + step).min(STRONGEST)
        } else {
            first
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strengths at each quarter of a second.
    fn quarters(setting: [u8; 4], longest: u8) -> Vec<u32> {
        let mut motor = Motor::new();
        motor.longest = longest;
        let start = 5 * CLOCK;
        assert!(motor.set(setting, start));
        let strength = |i| motor.strength(start + i * CLOCK / 4 + 1);
        (0..24).map(strength).collect()
    }

    fn padded(strengths: &[u32]) -> Vec<u32> {
        let mut strengths = strengths.to_vec();
        strengths.resize(24, 0);
        strengths
    }

    #[test]
    fn the_motor_stops_by_itself() {
        // One turn at 4 a second; on and on for five seconds, and for as long as is wanted.
        assert_eq!(quarters([0x10, 0x50, 7, 0], 19), padded(&[5]));
        assert_eq!(quarters([0x11, 0x50, 7, 0], 19), padded(&[5; 20]));
        assert_eq!(quarters([0x11, 0x03, 7, 0], 2), padded(&[3; 3]));
        assert_eq!(quarters([0x11, 0x00, 7, 0], 19), padded(&[]));
    }

    #[test]
    fn strengths_fade_and_grow() {
        assert_eq!(quarters([0x10, 0xC0, 7, 1], 19), padded(&[4, 3, 2, 1]));
        assert_eq!(quarters([0x10, 0xA0, 7, 2], 19), padded(&[2, 2, 1, 1]));
        assert_eq!(quarters([0x10, 0x0C, 7, 1], 19), padded(&[4, 5, 6]));
        assert_eq!(
            quarters([0x11, 0xB0, 7, 1], 6),
            padded(&[3, 2, 1, 3, 2, 1, 3])
        );
    }

    #[test]
    fn settings_without_sense_are_refused() {
        let mut motor = Motor::new();
        for setting in [
            [0x00, 0x10, 7, 0],
            [0x20, 0x10, 7, 0],
            [0x10, 0x98, 7, 1],
            [0x10, 0x90, 7, 0],
            [0x10, 0x11, 7, 0],
        ] {
            assert!(!motor.set(setting, 0), "{setting:X?}");
        }
        assert_eq!(motor.setting, [0x10, 0, 0, 0]);
    }
}
