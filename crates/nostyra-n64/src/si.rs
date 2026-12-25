//! The Serial Interface and the PIF behind it: controllers and EEPROM.

use crate::console::{interrupt, Console, Event};

pub const EEPROM: usize = 2048;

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
    pub controllers: [Controller; 4],
    pub eeprom: Box<[u8; EEPROM]>,
    /// The running transfer goes from the PIF to RAM.
    reading: bool,
    busy: bool,
}

impl Si {
    pub fn new() -> Self {
        Self {
            ram_address: 0,
            pif: [0; 64],
            controllers: [Controller::default(); 4],
            eeprom: Box::new([0xFF; EEPROM]),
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
    fn talk(&mut self) {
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
                    self.answer(channel, at + 1, command, answer, receive);
                    channel += 1;
                    at = answer + receive;
                }
            }
        }
    }

    fn answer(
        &mut self,
        channel: usize,
        length: usize,
        command: usize,
        answer: usize,
        receive: usize,
    ) {
        let kind = self.pif[command];
        let mut bytes = [0u8; 8];
        let known = match (channel, kind) {
            // Who is there: a controller without anything in its slot, or an EEPROM.
            (0, 0 | 0xFF) => {
                bytes[0] = 5;
                3
            }
            (0, 1) => {
                let Controller { buttons, stick } = self.controllers[channel];
                bytes[..2].copy_from_slice(&buttons.to_be_bytes());
                bytes[2] = stick[0] as u8;
                bytes[3] = stick[1] as u8;
                4
            }
            (4, 0 | 0xFF) => {
                bytes[1] = 0x80;
                3
            }
            (4, 4) => {
                let block = usize::from(self.pif[command + 1]) * 8;
                bytes.copy_from_slice(&self.eeprom[block..block + 8]);
                8
            }
            (4, 5) if command + 10 <= 64 => {
                let block = usize::from(self.pif[command + 1]) * 8;
                self.eeprom[block..block + 8].copy_from_slice(&self.pif[command + 2..command + 10]);
                1
            }
            _ => 0,
        };
        if known == 0 {
            // Nobody there.
            self.pif[length] |= 0x80;
            return;
        }
        let count = receive.min(known);
        self.pif[answer..answer + count].copy_from_slice(&bytes[..count]);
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
                self.si.talk();
            }
            for n in 0..64 {
                self.ram
                    .write8(self.si.ram_address + n, self.si.pif[n as usize]);
            }
            self.code.written_range(self.si.ram_address as usize, 64);
        }
        self.interrupt(interrupt::SI);
    }
}
