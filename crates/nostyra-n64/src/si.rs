//! The Serial Interface and the PIF behind it: controllers, what is plugged into them, and EEPROM.

use crate::console::{interrupt, Console, Event};
use crate::paks::Paks;
use crate::saves::Saves;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Controller {
    pub buttons: u16,
    pub stick: [i8; 2],
}

/// Where a game puts a question for the chip in the cartridge.
const QUESTION: std::ops::Range<usize> = 48..63;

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
    pub ram_address: u32,
    pub pif: [u8; 64],
    /// `None` where nothing is connected.
    pub controllers: [Option<Controller>; 4],
    pub paks: Paks,
    /// The running transfer goes from the PIF to RAM.
    reading: bool,
    busy: bool,
}

impl Si {
    /// See `Console::mend_times`.
    pub fn mend(&mut self) {
        self.ram_address &= 0x00FF_FFF8;
    }

    pub fn new() -> Self {
        Self {
            ram_address: 0,
            pif: [0; 64],
            controllers: [None; 4],
            paks: Paks::default(),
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
                        let command = &self.pif[command..answer];
                        match self.controllers[channel] {
                            Some(controller) => {
                                let mut pak = (&mut self.paks, channel, &mut *saves);
                                ask_controller(controller, command, &mut bytes, &mut pak)
                            }
                            None => 0,
                        }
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
}

/// Returns the length of the answer, 0 without one.
fn ask_controller(
    controller: Controller,
    command: &[u8],
    answer: &mut [u8; 33],
    (paks, port, saves): &mut (&mut Paks, usize, &mut Saves),
) -> usize {
    match command {
        // Who is there: a controller with something in its slot.
        [0 | 0xFF, ..] => {
            answer[..3].copy_from_slice(&[5, 0, 1]);
            3
        }
        [1, ..] => {
            let Controller { buttons, stick } = controller;
            answer[..2].copy_from_slice(&buttons.to_be_bytes());
            answer[2] = stick[0] as u8;
            answer[3] = stick[1] as u8;
            4
        }
        // The lower bits of the address are a check of the others.
        [2, high, low] => {
            let at = usize::from(*high) << 8 | usize::from(*low & 0xE0);
            answer[..32].copy_from_slice(&paks.read(*port, at, saves));
            answer[32] = checksum(&answer[..32]);
            33
        }
        [3, high, low, data @ ..] if data.len() == 32 => {
            let at = usize::from(*high) << 8 | usize::from(*low & 0xE0);
            paks.write(*port, at, data, saves);
            answer[0] = checksum(data);
            1
        }
        _ => 0,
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

/// The controller's check of 32 bytes.
fn checksum(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |sum, byte| {
        (0..8).fold(sum ^ byte, |sum, _| {
            sum << 1 ^ (0x85 & (sum >> 7).wrapping_neg())
        })
    })
}

nostyra_core_kit::state_fields!(Si: ram_address, pif, paks, reading, busy);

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
            if self.si.pif[63] & 2 != 0 {
                let chip = self.cartridge.boot_chip();
                chip.answer(&mut self.si.pif[QUESTION]);
                // The PIF leaves these behind.
                self.si.pif[QUESTION.start - 2..QUESTION.start].fill(0);
                self.si.pif[63] = 0;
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
