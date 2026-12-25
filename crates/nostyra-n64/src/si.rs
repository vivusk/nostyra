//! The Serial Interface and the PIF behind it: controllers, what is plugged into them, and EEPROM.

use crate::console::{interrupt, Console, Event};
use crate::saves::{Saves, PAK};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Controller {
    pub buttons: u16,
    pub stick: [i8; 2],
}

/// How far the stick of a real controller goes.
const STICK: i32 = 80;

impl Controller {
    /// From the libretro buttons, in the layout of `system-catalog`.
    pub fn from_input(pad: u16, sticks: [i16; 4]) -> Self {
        let pressed = |n: u32| pad >> n & 1 != 0;
        let mut buttons = 0;
        // (libretro button, bit of the controller)
        for (from, to) in [
            (0, 15),
            (1, 14),
            (12, 13),
            (3, 12),
            (4, 11),
            (5, 10),
            (6, 9),
            (7, 8),
            (10, 5),
            (11, 4),
        ] {
            buttons |= u16::from(pressed(from)) << to;
        }
        let [x, y, cx, cy] = sticks.map(i32::from);
        const HALF: i32 = 0x4000;
        // C-Up, C-Down, C-Left, C-Right.
        for (holds, to) in [
            (cy < -HALF, 3),
            (cy > HALF, 2),
            (cx < -HALF, 1),
            (cx > HALF, 0),
        ] {
            buttons |= u16::from(holds) << to;
        }
        Self {
            buttons,
            stick: [(x * STICK / 0x7FFF) as i8, (-y * STICK / 0x7FFF) as i8],
        }
    }
}

pub struct Si {
    ram_address: u32,
    pub pif: [u8; 64],
    /// `None` where nothing is connected.
    pub controllers: [Option<Controller>; 4],
    /// The running transfer goes from the PIF to RAM.
    reading: bool,
    busy: bool,
}

impl Si {
    pub fn new() -> Self {
        Self {
            ram_address: 0,
            pif: [0; 64],
            controllers: [None; 4],
            reading: false,
            busy: false,
        }
    }

    pub fn read(&self, register: u32, interrupts: u32) -> u32 {
        match register {
            0 => self.ram_address,
            6 => u32::from(self.busy) | u32::from(interrupts & interrupt::SI != 0) << 12,
            _ => 0,
        }
    }

    pub fn read_ram(&self, at: u32) -> u32 {
        if at & 0x7C0 != 0x7C0 {
            return 0;
        }
        let at = at as usize & 0x3C;
        u32::from_be_bytes(std::array::from_fn(|n| self.pif[at + n]))
    }

    pub fn write_ram(&mut self, at: u32, value: u32) {
        if at & 0x7C0 == 0x7C0 {
            let at = at as usize & 0x3C;
            self.pif[at..at + 4].copy_from_slice(&value.to_be_bytes());
        }
    }

    /// Does what the commands in the PIF's memory ask for.
    pub fn talk(&mut self, saves: &mut Saves, large_eeprom: bool) {
        let mut at = 0;
        let mut channel = 0;
        while at < 63 && channel < 6 {
            let send = self.pif[at];
            match send {
                0xFF | 0xFD => at += 1,
                0xFE => break,
                0 => {
                    channel += 1;
                    at += 1;
                }
                _ => {
                    let send = usize::from(send & 0x3F);
                    let receive = usize::from(self.pif[at + 1] & 0x3F);
                    let command = at + 2;
                    let answer = command + send;
                    if answer + receive > 63 {
                        break;
                    }
                    let mut bytes = [0; 33];
                    let known = if channel < 4 {
                        self.ask_controller(channel, &self.pif[command..answer], &mut bytes, saves)
                    } else {
                        ask_cartridge(&self.pif[command..answer], &mut bytes, saves, large_eeprom)
                    };
                    if known == 0 {
                        // Nobody there.
                        self.pif[at + 1] |= 0x80;
                    } else {
                        let count = receive.min(known);
                        self.pif[answer..answer + count].copy_from_slice(&bytes[..count]);
                    }
                    channel += 1;
                    at = answer + receive;
                }
            }
        }
    }

    /// Returns the length of the answer, 0 without one.
    fn ask_controller(
        &self,
        port: usize,
        command: &[u8],
        answer: &mut [u8; 33],
        saves: &mut Saves,
    ) -> usize {
        let Some(controller) = self.controllers[port] else {
            return 0;
        };
        let has_pak = port == 0;
        match command {
            // Who is there: a controller, and whether something is in its slot.
            [0 | 0xFF, ..] => {
                answer[..3].copy_from_slice(&[5, 0, if has_pak { 1 } else { 2 }]);
                3
            }
            [1, ..] => {
                let Controller { buttons, stick } = controller;
                answer[..2].copy_from_slice(&buttons.to_be_bytes());
                answer[2] = stick[0] as u8;
                answer[3] = stick[1] as u8;
                4
            }
            [2, high, low] => {
                let at = usize::from(*high) << 8 | usize::from(*low & 0xE0);
                if has_pak && at < PAK {
                    answer[..32].copy_from_slice(saves.pak(port, at));
                }
                answer[32] = checksum(&answer[..32], has_pak);
                33
            }
            [3, high, low, data @ ..] if data.len() == 32 => {
                let at = usize::from(*high) << 8 | usize::from(*low & 0xE0);
                if has_pak && at < PAK {
                    saves.pak(port, at).copy_from_slice(data);
                }
                answer[0] = checksum(data, has_pak);
                1
            }
            _ => 0,
        }
    }
}

fn ask_cartridge(command: &[u8], answer: &mut [u8; 33], saves: &mut Saves, large: bool) -> usize {
    // The small one ignores the upper bits.
    let blocks = if large { 256 } else { 64 };
    match command {
        [0 | 0xFF, ..] => {
            answer[1] = if large { 0xC0 } else { 0x80 };
            3
        }
        [4, block] => {
            answer[..8].copy_from_slice(saves.eeprom(usize::from(*block) % blocks));
            8
        }
        [5, block, data @ ..] if data.len() == 8 => {
            saves
                .eeprom(usize::from(*block) % blocks)
                .copy_from_slice(data);
            1
        }
        _ => 0,
    }
}

/// The controller's check of 32 bytes, turned around if there is nothing in its slot.
fn checksum(data: &[u8], has_pak: bool) -> u8 {
    let sum = data.iter().fold(0u8, |sum, byte| {
        (0..8).fold(sum ^ byte, |sum, _| {
            sum << 1 ^ (0x85 & (sum >> 7).wrapping_neg())
        })
    });
    if has_pak {
        sum
    } else {
        !sum
    }
}

nostyra_core_kit::state_fields!(Si: ram_address, pif, reading, busy);

impl Console {
    pub(crate) fn write_si(&mut self, register: u32, value: u32, now: u64) {
        match register {
            0 => self.si.ram_address = value & 0x00FF_FFF8,
            1 | 4 => {
                self.si.reading = register == 1;
                self.si.busy = true;
                if register == 4 {
                    self.before_reading(self.si.ram_address as usize, 64);
                    for n in 0..64 {
                        self.si.pif[n as usize] = self.ram.read8(self.si.ram_address + n);
                    }
                }
                self.schedule(Event::Si, now + 12_000);
            }
            6 => {
                self.mi_interrupts &= !interrupt::SI;
                self.next_event = 0;
            }
            _ => {}
        }
    }

    pub(crate) fn finish_si(&mut self) {
        self.si.busy = false;
        if self.si.reading {
            // The controllers are asked when the answer is fetched.
            if self.si.pif[63] & 1 != 0 {
                let large = self.cartridge.has_large_eeprom;
                self.si.talk(&mut self.saves, large);
            }
            self.before_writing(self.si.ram_address as usize, 64);
            for n in 0..64 {
                self.ram
                    .write8(self.si.ram_address + n, self.si.pif[n as usize]);
            }
        }
        self.interrupt(interrupt::SI);
    }
}
