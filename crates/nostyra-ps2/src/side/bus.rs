//! What the other computer's processor finds at an address.

use super::{Side, MEMORY};

/// The registers between the two computers.
const LINK: u32 = 0x1D00_0000;
pub const SOUND: u32 = 0x1F90_0000;

macro_rules! access {
    ($read:ident $write:ident $type:ty, $bytes:literal) => {
        #[inline(always)]
        pub fn $read(&mut self, at: u32) -> $type {
            let at = at & 0x1FFF_FFFF & !($bytes - 1);
            if at < 0x80_0000 {
                let at = at as usize & (MEMORY - 1);
                let mut bytes = [0; $bytes];
                bytes.copy_from_slice(&self.memory[at..at + $bytes]);
                return <$type>::from_le_bytes(bytes);
            }
            self.read_register(at, $bytes) as $type
        }

        #[inline(always)]
        pub fn $write(&mut self, at: u32, value: $type) {
            let at = at & 0x1FFF_FFFF & !($bytes - 1);
            if at < 0x80_0000 {
                let at = at as usize & (MEMORY - 1);
                self.memory[at..at + $bytes].copy_from_slice(&value.to_le_bytes());
                return;
            }
            self.write_register(at, $bytes, u32::from(value));
        }
    };
}

impl Side {
    access!(read8 write8 u8, 1);
    access!(read16 write16 u16, 2);
    access!(read32 write32 u32, 4);

    /// Part of the memory; shorter if it ends before.
    pub fn stretch(&self, at: u32, bytes: u32) -> &[u8] {
        let from = at as usize & (MEMORY - 1);
        &self.memory[from..(from + bytes as usize).min(MEMORY)]
    }

    pub fn put(&mut self, at: u32, data: &[u8]) {
        let from = at as usize & (MEMORY - 1);
        let room = (MEMORY - from).min(data.len());
        self.memory[from..from + room].copy_from_slice(&data[..room]);
    }

    pub fn text(&self, at: u32) -> String {
        let bytes = self.stretch(at, 1024);
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    }

    fn read_register(&mut self, at: u32, bytes: u32) -> u32 {
        let word = match at & !3 {
            0x1F80_0000..=0x1F80_03FF => {
                let from = at as usize & 0x3FC;
                let b = &self.scratch[from..from + 4];
                u32::from_le_bytes([b[0], b[1], b[2], b[3]])
            }
            0x1F80_1070 => self.io.stat,
            0x1F80_1074 => self.io.mask,
            0x1F80_1078 => u32::from(std::mem::take(&mut self.io.on)),
            0x1F80_1080..=0x1F80_10FF | 0x1F80_1500..=0x1F80_157F => self.read_dma(at & !3),
            0x1F80_1100..=0x1F80_112F | 0x1F80_1480..=0x1F80_14AF => self.read_timer(at & !3),
            0x1F80_8200..=0x1F80_82FF => return self.read_serial(at, bytes),
            0x1F90_0000..=0x1F90_07FF => {
                let low = u32::from(self.read_sound(at & 0x7FE));
                if bytes < 4 {
                    return low >> (at % 2 * 8);
                }
                return low | u32::from(self.read_sound(at & 0x7FE | 2)) << 16;
            }
            LINK..=0x1D00_0060 => self.read_link(at >> 4 & 7),
            _ => {
                self.note(|| format!("reads the register {at:08X}"));
                0
            }
        };
        word >> (at % 4 * 8)
    }

    fn write_register(&mut self, at: u32, bytes: u32, value: u32) {
        match at & !3 {
            0x1F80_0000..=0x1F80_03FF => {
                let from = at as usize & 0x3FF;
                let data = value.to_le_bytes();
                self.scratch[from..from + bytes as usize].copy_from_slice(&data[..bytes as usize]);
            }
            0x1F80_1070 => self.io.stat &= value,
            0x1F80_1074 => {
                self.io.mask = value;
                self.look = true;
            }
            0x1F80_1078 => {
                self.io.on = value & 1 != 0;
                self.look = true;
            }
            0x1F80_1080..=0x1F80_10FF | 0x1F80_1500..=0x1F80_157F => {
                self.write_dma_part(at, bytes, value);
            }
            0x1F80_1100..=0x1F80_112F | 0x1F80_1480..=0x1F80_14AF => {
                self.write_timer(at & !3, value);
            }
            0x1F80_8200..=0x1F80_82FF => self.write_serial(at, value),
            0x1F90_0000..=0x1F90_07FF => {
                self.write_sound(at & 0x7FE, value as u16);
                if bytes == 4 {
                    self.write_sound(at & 0x7FE | 2, (value >> 16) as u16);
                }
            }
            LINK..=0x1D00_0060 => self.write_link(at >> 4 & 7, value),
            // Speeds of the bus, and the cache's control.
            0x1F80_1000..=0x1F80_1063 | 0x1F80_1400..=0x1F80_147F | 0x1F80_15A0 | 0x1FFE_0130 => {}
            _ => self.note(|| format!("writes {value:X} into the register {at:08X}")),
        }
    }
}
