//! The cartridge: the ROM in any of the three byte orders.

use crate::memory::Ram;

pub struct Cartridge {
    /// In the word order of `memory.rs`.
    rom: Vec<u8>,
    pub is_pal: bool,
    /// The two letters in the middle of its code, which say what game it is.
    pub code: [u8; 2],
    /// The EEPROM has 2048 bytes, not 512.
    pub has_large_eeprom: bool,
}

const LARGEST: usize = 64 << 20;
pub const IDENTITY: usize = 0x30;

/// The games with the larger EEPROM, by the two letters in the middle of their code. Games
/// ask for the size, and some do not save if they get another answer.
const LARGE_EEPROMS: [[u8; 2]; 23] = [
    *b"B7", *b"GT", *b"FU", *b"CW", *b"CZ", *b"D6", *b"DO", *b"D2", *b"3D", *b"MX", *b"GC", *b"IM",
    *b"NB", *b"MV", *b"M8", *b"EV", *b"PP", *b"UB", *b"PD", *b"RZ", *b"R7", *b"EP", *b"YS",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BootChip {
    Cic6103,
    Cic6105,
    Cic6106,
    /// The 6101 and 6102 work alike.
    Other,
}

impl BootChip {
    /// The number that the loader expects from the chip.
    pub fn seed(self) -> u32 {
        match self {
            Self::Cic6103 => 0x78,
            Self::Cic6105 => 0x91,
            Self::Cic6106 => 0x85,
            Self::Other => 0x3F,
        }
    }
}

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
        let code = [rom[0x3C ^ 3], rom[0x3D ^ 3]];
        let has_large_eeprom = match &code {
            // Programs of today can say what they need.
            b"ED" => rom[0x3F ^ 3] >> 4 == 2,
            code => LARGE_EEPROMS.contains(code),
        };
        Some(Self {
            rom,
            is_pal,
            code,
            has_large_eeprom,
        })
    }

    /// Header and loader, in the order of the console.
    pub fn head(&self) -> [u8; 0x1000] {
        std::array::from_fn(|n| self.rom[n ^ 3])
    }

    /// What tells games, and versions of them, apart: checksums over the program, the title,
    /// the code with the region, and the version.
    pub fn identity(&self) -> [u8; IDENTITY] {
        std::array::from_fn(|n| self.rom[(0x10 + n) ^ 3])
    }

    /// Each kind of chip that guards a cartridge comes with its own loader, so the loader
    /// tells which one it is.
    pub fn boot_chip(&self) -> BootChip {
        match crc32(&self.head()[0x40..]) {
            0x0B05_0EE0 => BootChip::Cic6103,
            0x98BC_2C86 => BootChip::Cic6105,
            0xACC8_580A => BootChip::Cic6106,
            _ => BootChip::Other,
        }
    }

    pub fn read32(&self, at: u32) -> u32 {
        let at = at as usize & 0x0FFF_FFFC;
        match self.rom.get(at..at + 4) {
            Some(bytes) => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            None => (at as u32 & 0xFFFF) << 16 | at as u32 & 0xFFFF,
        }
    }

    pub fn copy(&self, from: u32, ram: &mut Ram, to: u32, length: u32) {
        if length == 0 {
            // `to` may lie behind the end of RAM.
            return;
        }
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

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            sum >> 1 ^ (0xEDB8_8320 & (sum & 1).wrapping_neg())
        })
    })
}
