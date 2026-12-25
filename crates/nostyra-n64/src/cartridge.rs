//! The cartridge: the ROM in any of the three byte orders.

use crate::memory::Ram;

pub struct Cartridge {
    /// In the word order of `memory.rs`.
    rom: Vec<u8>,
    pub is_pal: bool,
}

const LARGEST: usize = 64 << 20;

impl Cartridge {
    pub fn new(file: &[u8]) -> Option<Self> {
        let magic = file.first_chunk::<4>()?;
        // Where the console's byte `n` is, within a word.
        let order = match magic {
            [0x80, 0x37, ..] => 0,
            [0x37, 0x80, ..] => 1,
            [_, _, 0x37, 0x80] => 3,
            _ => return None,
        };
        if file.len() < 0x1000 || file.len() > LARGEST {
            return None;
        }
        let mut rom = file.to_vec();
        rom.resize(file.len().next_multiple_of(4), 0);
        if order != 3 {
            for word in rom.as_chunks_mut::<4>().0 {
                let old = [word[0], word[1], word[2], word[3]];
                for n in 0..4 {
                    word[n ^ 3] = old[n ^ order];
                }
            }
        }
        // Country codes of the PAL regions.
        let country = rom[0x3E ^ 3];
        let is_pal = matches!(
            country,
            b'D' | b'F' | b'I' | b'P' | b'S' | b'U' | b'X' | b'Y' | b'H' | b'L' | b'W'
        );
        Some(Self { rom, is_pal })
    }

    /// Header and loader, in the order of the console.
    pub fn head(&self) -> [u8; 0x1000] {
        std::array::from_fn(|n| self.rom[n ^ 3])
    }

    /// What the loader expects from the chip that guards the cartridge. Only the usual chip
    /// so far.
    pub fn boot_seed(&self) -> u32 {
        0x3F
    }

    pub fn read32(&self, at: u32) -> u32 {
        let at = at as usize & 0x0FFF_FFFC;
        match self.rom.get(at..at + 4) {
            Some(bytes) => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            None => (at as u32 & 0xFFFF) << 16 | at as u32 & 0xFFFF,
        }
    }

    pub fn copy(&self, from: u32, ram: &mut Ram, to: u32, length: u32) {
        let from = from as usize & 0x0FFF_FFFF;
        let (to, length) = (to as usize, length as usize);
        if (from | to) & 3 == 0 && from + length <= self.rom.len() {
            let whole = length & !3;
            ram.bytes[to..to + whole].copy_from_slice(&self.rom[from..from + whole]);
            for n in whole..length {
                ram.bytes[(to + n) ^ 3] = self.rom[(from + n) ^ 3];
            }
            return;
        }
        for n in 0..length {
            ram.bytes[(to + n) ^ 3] = self.rom.get((from + n) ^ 3).copied().unwrap_or(0);
        }
    }
}
