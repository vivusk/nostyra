//! The serial bus of memory cards and of the chip with the clock and the settings.

use crate::console::Console;

const CLOCK: u32 = 0x80_0000;
const SETTINGS: u32 = 0x80_0004;

pub struct Exi {
    channels: [Channel; 3],
    settings: [u8; 64],
    pub text: String,
}

#[derive(Default, Clone, Copy)]
struct Channel {
    status: u32,
    address: u32,
    length: u32,
    control: u32,
    data: u32,
    /// The first word after the chip was selected.
    command: Option<u32>,
    position: u32,
}

impl Default for Exi {
    fn default() -> Self {
        let mut settings = [0u8; 64];
        // Stereo, and the first start is over.
        settings[0x13] = 0x2C;
        let (mut sum, mut inverse) = (0u16, 0u16);
        for pair in settings[0x0C..0x14].as_chunks::<2>().0 {
            let half = u16::from_be_bytes([pair[0], pair[1]]);
            sum = sum.wrapping_add(half);
            inverse = inverse.wrapping_add(!half);
        }
        settings[..2].copy_from_slice(&sum.to_be_bytes());
        settings[2..4].copy_from_slice(&inverse.to_be_bytes());
        Self {
            channels: [Channel::default(); 3],
            settings,
            text: String::new(),
        }
    }
}

impl Exi {
    pub fn interrupt(&self) -> bool {
        self.channels
            .iter()
            .any(|c| c.status & c.status << 1 & 0x80A != 0)
    }

    pub fn read(&self, at: u32) -> u32 {
        let Some(c) = self.channels.get(((at & 0x3F) / 0x14) as usize) else {
            return 0;
        };
        match (at & 0x3F) % 0x14 {
            0 => c.status,
            4 => c.address,
            8 => c.length,
            12 => c.control,
            _ => c.data,
        }
    }
}

impl Console {
    pub fn exi_write(&mut self, at: u32, value: u32) {
        let number = ((at & 0x3F) / 0x14) as usize;
        let Some(c) = self.exi.channels.get_mut(number) else {
            return;
        };
        match (at & 0x3F) % 0x14 {
            0 => {
                let flags = c.status & 0x80A & !value;
                if (c.status ^ value) & 0x380 != 0 {
                    c.command = None;
                }
                c.status = value & !0x180A | flags;
            }
            4 => c.address = value & 0x03FF_FFE0,
            8 => c.length = value & 0x03FF_FFE0,
            12 => {
                c.control = value & !1;
                if value & 1 != 0 {
                    self.exi_transfer(number, value);
                    self.exi.channels[number].status |= 8;
                    self.look_for_interrupts();
                }
            }
            _ => c.data = value,
        }
    }

    fn exi_transfer(&mut self, number: usize, control: u32) {
        let c = self.exi.channels[number];
        let write = control >> 2 & 3 == 1;
        let chip = c.status >> 7 & 7;
        if control & 2 != 0 {
            let bytes = c.length as usize;
            if !write {
                let data: Vec<u8> = (0..bytes).map(|_| self.exi_byte(number, chip, 0)).collect();
                if let Some(block) = self.ram_block(c.address, bytes) {
                    block.copy_from_slice(&data);
                }
            }
            return;
        }
        let count = (control >> 4 & 3) + 1;
        if write {
            if self.exi.channels[number].command.is_none() && count == 4 {
                self.exi.channels[number].command = Some(c.data);
                self.exi.channels[number].position = 0;
            } else {
                for i in 0..count {
                    self.exi_byte(number, chip, (c.data >> (24 - 8 * i)) as u8);
                }
            }
        } else {
            let mut data = 0;
            for i in 0..count {
                data |= u32::from(self.exi_byte(number, chip, 0)) << (24 - 8 * i);
            }
            self.exi.channels[number].data = data;
        }
    }

    fn exi_byte(&mut self, number: usize, chip: u32, value: u8) -> u8 {
        let c = &mut self.exi.channels[number];
        let Some(command) = c.command else { return 0 };
        if number != 0 || chip != 2 {
            // No memory card and nothing else there.
            return 0;
        }
        let at = (command & 0x7FFF_FFFF) >> 6;
        let position = c.position;
        c.position += 1;
        if command >> 31 != 0 {
            if at == 0x80_0400 {
                let letter = if value == b'\r' { '\n' } else { value as char };
                self.exi.text.push(letter);
            } else if (SETTINGS..SETTINGS + 64).contains(&at) {
                let place = (at - SETTINGS + position) as usize;
                if let Some(byte) = self.exi.settings.get_mut(place) {
                    *byte = value;
                }
            }
            return 0;
        }
        match at {
            // Seconds since the year 2000; always the same start.
            CLOCK => {
                let seconds = 800_000_000 + (self.now() / crate::console::CPU_HZ) as u32;
                seconds.to_be_bytes()[(position & 3) as usize]
            }
            _ if at >= SETTINGS => {
                let place = (at - SETTINGS + position) as usize;
                self.exi.settings.get(place).copied().unwrap_or(0)
            }
            _ => 0,
        }
    }
}
