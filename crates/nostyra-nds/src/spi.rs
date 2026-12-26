//! The ARM7's serial bus: power management, settings chip and touch screen.

use nostyra_core_kit::state_fields;

use crate::console::{Console, ARM7};
use crate::firmware::{self, END_SIZE};
use crate::interrupts::line;
use crate::video::SCREEN;

/// Bits of SPICNT.
const HOLDS: u16 = 1 << 11;
const INTERRUPT: u16 = 1 << 14;
const ENABLED: u16 = 1 << 15;

const POWER: u16 = 0;
const SETTINGS: u16 = 1;
const TOUCH: u16 = 2;

/// Commands to the settings chip.
const READ: u8 = 3;
const READ_FAST: u8 = 0x0B;
const READ_STATUS: u8 = 5;
const READ_NUMBER: u8 = 0x9F;
const ENABLE_WRITES: u8 = 6;
const DISABLE_WRITES: u8 = 4;
const PROGRAM: u8 = 2;
const WRITE_PAGE: u8 = 0x0A;
const ERASE_PAGE: u8 = 0xDB;

const WRITES_ENABLED: u8 = 2;

#[derive(Clone, PartialEq, Debug)]
pub struct Spi {
    control: u16,
    data: u8,
    /// Bytes since a device was selected.
    received: u32,
    /// The first of them.
    command: u8,
    address: u32,
    /// The settings chip allows writes.
    can_write: bool,
    /// The part of it that games write to: how to reach the internet, and the settings.
    pub chip_end: [u8; END_SIZE],
    /// Registers of the power management.
    power: [u8; 4],
    /// The touch screen's last measurement, still to be sent.
    measured: u16,
    /// Where the pen is, in pixels of the lower screen.
    pub pen: [u8; 2],
    pub pressed: bool,
    /// Somebody blows into the microphone.
    pub blows: bool,
}

state_fields!(Spi: control, data, received, command, address, can_write, chip_end, power, measured, pen, pressed,
    blows);

/// What the microphone gives without any sound.
const SILENCE: u16 = 0x800;

/// Loud noise, more of it low than high, that runs into both ends as real blowing does: games
/// look for that. Not to the very bottom, which some of them take for a fault. It depends on
/// nothing but the time.
fn blowing(now: u64) -> u16 {
    let noise = |time: u64, most: u32| {
        let mixed = (time as u32).wrapping_mul(0x9E37_79B1);
        let mixed = (mixed ^ mixed >> 15).wrapping_mul(0x85EB_CA77);
        ((mixed ^ mixed >> 13) >> 8) % most
    };
    // Changes at about 2 and 8 kHz.
    let loud = noise(now >> 15, 0x1600) + noise(now >> 13, 0x9C0);
    loud.saturating_sub(0x7E0).clamp(0x10, 0xFFF) as u16
}

impl Spi {
    pub fn new() -> Self {
        Self {
            control: 0,
            data: 0,
            received: 0,
            command: 0,
            address: 0,
            can_write: false,
            chip_end: firmware::make_end(),
            // Sound and both lights are on.
            power: [0x0D, 0, 0, 0],
            measured: 0,
            pen: [0; 2],
            pressed: false,
            blows: false,
        }
    }

    pub fn repair(&mut self) {
        self.pen[1] = self.pen[1].min(SCREEN as u8 - 1);
    }

    pub fn read(&self) -> u32 {
        u32::from(self.control) | u32::from(self.data) << 16
    }

    fn exchange_power(&mut self, value: u8) -> u8 {
        if self.received == 0 {
            self.command = value;
            return 0;
        }
        let index = usize::from(self.command & 3);
        if self.command & 0x80 != 0 {
            return self.power[index];
        }
        self.power[index] = match index {
            0 => value & 0x7F,
            // The battery is full whatever anybody writes.
            1 => 0,
            2 => value & 1,
            _ => value & 3,
        };
        0
    }

    fn exchange_settings(&mut self, value: u8, chip: &[u8]) -> u8 {
        if self.received == 0 {
            self.command = value;
            self.address = 0;
            match value {
                ENABLE_WRITES => self.can_write = true,
                DISABLE_WRITES => self.can_write = false,
                _ => {}
            }
            return 0;
        }
        match (self.command, self.received) {
            (READ_NUMBER, n) => [0x20, 0x40, 0x12].get(n as usize - 1).map_or(0, |&id| id),
            (READ_STATUS, _) if self.can_write => WRITES_ENABLED,
            (READ_STATUS, _) => 0,
            (READ | READ_FAST | PROGRAM | WRITE_PAGE | ERASE_PAGE, 1..=3) => {
                self.address = self.address << 8 | u32::from(value);
                if self.command == ERASE_PAGE && self.received == 3 && self.can_write {
                    let first = self.address & !0xFF;
                    for address in first..first + 0x100 {
                        self.write_settings(address, |_| 0xFF);
                    }
                }
                0
            }
            (READ_FAST, 4) => 0,
            (READ | READ_FAST, _) => {
                let at = self.address as usize % firmware::SIZE;
                self.address = self.address.wrapping_add(1);
                match at.checked_sub(firmware::END) {
                    Some(at) => self.chip_end[at % END_SIZE],
                    None => chip.get(at).map_or(0xFF, |&byte| byte),
                }
            }
            (PROGRAM | WRITE_PAGE, _) if self.can_write => {
                let programs = self.command == PROGRAM;
                self.write_settings(
                    self.address,
                    |old| {
                        if programs {
                            old & value
                        } else {
                            value
                        }
                    },
                );
                // It stays in its page.
                let next = self.address.wrapping_add(1) & 0xFF;
                self.address = self.address & !0xFF | next;
                0
            }
            _ => 0,
        }
    }

    fn write_settings(&mut self, address: u32, change: impl Fn(u8) -> u8) {
        let at = address as usize % firmware::SIZE;
        if let Some(at) = at.checked_sub(firmware::END) {
            let byte = &mut self.chip_end[at % END_SIZE];
            *byte = change(*byte);
        }
    }

    /// The end of a transfer is the end of a write.
    fn deselect(&mut self) {
        let device = self.control >> 8 & 3;
        if device == SETTINGS && matches!(self.command, PROGRAM | WRITE_PAGE | ERASE_PAGE) {
            self.can_write = false;
        }
        self.received = 0;
    }

    fn exchange_touch(&mut self, value: u8, now: u64) -> u8 {
        // An empty bit comes before the twelve of the result.
        let answer = if self.received & 1 != 0 {
            self.measured >> 5
        } else {
            self.measured << 3
        };
        let answer = answer as u8;
        if value & 0x80 != 0 {
            self.received = 0;
            self.measured = self.measure(value >> 4 & 7, now);
            if value & 8 != 0 {
                self.measured &= 0xFF0;
            }
        }
        answer
    }

    fn measure(&self, channel: u8, now: u64) -> u16 {
        let [x, y] = self.pen.map(u16::from);
        match (channel, self.pressed) {
            // Temperatures.
            (0, _) => 0x2F8,
            (7, _) => 0x37B,
            (1, true) => y << 4 | 8,
            (5, true) => x << 4 | 8,
            // How firmly the pen presses.
            (3, true) => 0x200,
            (4, true) => 0x400,
            (1 | 4, false) => 0xFFF,
            // The amplifier of the microphone is on.
            (6, _) if self.blows && self.power[2] & 1 != 0 => blowing(now),
            (6, _) => SILENCE,
            _ => 0,
        }
    }
}

impl Console {
    /// SPICNT and SPIDATA.
    pub(crate) fn write_spi(&mut self, value: u32, mask: u32, now: u64) {
        let spi = &mut self.spi;
        spi.control = (spi.control & !(mask as u16) | value as u16 & mask as u16) & 0xCF03;
        if mask >> 16 & 0xFF == 0 || spi.control & ENABLED == 0 {
            return;
        }
        let value = (value >> 16) as u8;
        spi.data = match spi.control >> 8 & 3 {
            POWER => spi.exchange_power(value),
            SETTINGS => spi.exchange_settings(value, &self.settings),
            TOUCH => spi.exchange_touch(value, now),
            _ => 0,
        };
        if spi.control & HOLDS != 0 {
            spi.received = spi.received.saturating_add(1);
        } else {
            spi.deselect();
        }
        if spi.control & INTERRUPT != 0 {
            self.request(ARM7, line::SERIAL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blowing_is_loud_noise_around_silence() {
        let mut spi = Spi::new();
        spi.blows = true;
        assert_eq!(spi.measure(6, 0), SILENCE, "the amplifier is off");
        spi.power[2] = 1;
        let heard: Vec<_> = (0..4000).map(|i| spi.measure(6, i << 13)).collect();
        let mean = heard.iter().map(|&at| u32::from(at)).sum::<u32>() / 4000;
        assert!((0x7A0..0x860).contains(&mean), "{mean:X}");
        assert!(heard.iter().all(|&at| (0x10..0x1000).contains(&at)));
        for end in [0x10, 0xFFF] {
            let there = heard.iter().filter(|&&at| at == end).count();
            assert!((400..1200).contains(&there), "{there} at {end:X}");
        }
    }

    #[test]
    fn the_touch_screen_sends_a_measurement_in_two_bytes() {
        let mut spi = Spi::new();
        (spi.pen, spi.pressed) = ([0x5A, 0x21], true);
        let mut send = |value| {
            let answer = spi.exchange_touch(value, 0);
            spi.received += 1;
            u32::from(answer)
        };
        send(0xD0);
        assert_eq!((send(0) << 8 | send(0x90)) >> 3, 0x5A8);
        assert_eq!((send(0) << 8 | send(0)) >> 3, 0x218);
    }
}
