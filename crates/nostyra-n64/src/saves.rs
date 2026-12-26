//! All that keeps its contents without power, in one block with the layout of the `.srm`
//! file of Mupen64Plus-Next: EEPROM, four Controller Paks, SRAM, Flash.
//!
//! A large SRAM has three banks. The second and the third are where the Flash would be: no
//! cartridge has both.
//!
//! SRAM and Flash are in the word order of `memory.rs`, as they are there; the others are
//! plain bytes.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::memory::{zeroed, Ram};
use crate::save_state::{fields, Bytes};

pub const EEPROM: usize = 0x800;
pub const PAK: usize = 0x8000;
const PAKS: usize = EEPROM;
const SRAM: usize = PAKS + 4 * PAK;
const SRAM_SIZE: usize = 0x8000;
const FLASH: usize = SRAM + SRAM_SIZE;
const FLASH_SIZE: usize = 0x2_0000;
pub const SIZE: usize = FLASH + FLASH_SIZE;

/// The part of the cartridge's address space where SRAM and Flash are.
pub const DOMAIN: std::ops::Range<u32> = 0x0800_0000..0x1000_0000;
/// Bit of the address where Flash takes its commands.
const COMMANDS: u32 = 1 << 16;

/// Type, maker and model of the first Flash chip that was used; all games know it. It counts
/// addresses in steps of two bytes.
const FLASH_CHIP: [u32; 2] = [0x1111_8001, 0x00C2_001E];
/// Ready, and the last erasing and writing went well. Nothing takes time here.
const FLASH_STATUS: u32 = 0x008C_008C;
const PAGE: usize = 128;
const SECTOR: usize = 128 * PAGE;

/// What can be seen where the Flash is.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum View {
    #[default]
    Contents,
    Status,
    Chip,
    Page,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Erase {
    #[default]
    Nothing,
    All,
    /// By the page that was named.
    Sector(u32),
}

pub struct Saves {
    pub bytes: Box<[u8; SIZE]>,
    /// The game has talked to a Flash chip. Otherwise there is SRAM.
    is_flash: bool,
    view: View,
    erase: Erase,
    page: [u8; PAGE],
}

/// The place of an address in SRAM.
fn in_sram(at: u32) -> usize {
    let bank = match at >> 18 & 3 {
        1 => FLASH,
        2 => FLASH + SRAM_SIZE,
        _ => SRAM,
    };
    bank + (at as usize & (SRAM_SIZE - 1))
}

impl Saves {
    pub fn new() -> Self {
        let mut bytes = zeroed();
        bytes.fill(0xFF);
        for pak in bytes[PAKS..SRAM].as_chunks_mut::<PAK>().0 {
            format_pak(pak);
        }
        Self {
            bytes,
            is_flash: false,
            view: View::default(),
            erase: Erase::default(),
            page: [0xFF; PAGE],
        }
    }

    /// Forgets everything but the contents.
    pub fn restart(&mut self) {
        self.is_flash = false;
        self.view = View::default();
        self.erase = Erase::default();
        self.page = [0xFF; PAGE];
    }

    pub fn eeprom(&mut self, block: usize) -> &mut [u8] {
        &mut self.bytes[block * 8..block * 8 + 8]
    }

    /// 32 bytes of a Controller Pak.
    pub fn pak(&mut self, port: usize, at: usize) -> &mut [u8] {
        let at = PAKS + port * PAK + at;
        &mut self.bytes[at..at + 32]
    }

    /// The bytes from `at` on, in the order of the console.
    fn byte(&self, at: u32, n: u32) -> u8 {
        let of_word = |word: u32| word.to_be_bytes()[n as usize & 3];
        if !self.is_flash {
            return self.bytes[in_sram(at + n) ^ 3];
        }
        match self.view {
            View::Contents => {
                let at = (at as usize & (COMMANDS as usize - 1)) * 2 + n as usize;
                self.bytes[FLASH + (at & (FLASH_SIZE - 1) ^ 3)]
            }
            View::Status => of_word(FLASH_STATUS),
            View::Chip => of_word(FLASH_CHIP[n as usize >> 2 & 1]),
            View::Page => self.page[(at + n) as usize & (PAGE - 1)],
        }
    }

    pub fn read32(&self, at: u32) -> u32 {
        u32::from_be_bytes(std::array::from_fn(|n| self.byte(at, n as u32)))
    }

    pub fn copy_to_ram(&self, from: u32, ram: &mut Ram, to: u32, length: u32) {
        for n in 0..length {
            ram.write8(to + n, self.byte(from, n));
        }
    }

    pub fn copy_from_ram(&mut self, to: u32, ram: &Ram, from: u32, length: u32) {
        for n in 0..length {
            let byte = ram.read8(from + n);
            let at = (to + n) as usize;
            if !self.is_flash {
                self.bytes[in_sram(to + n) ^ 3] = byte;
            } else if self.view == View::Page {
                self.page[at & (PAGE - 1)] = byte;
            }
        }
    }

    pub fn write32(&mut self, at: u32, value: u32) {
        if at & COMMANDS != 0 {
            self.is_flash = true;
            self.command(value);
        } else if !self.is_flash {
            let at = in_sram(at) & !3;
            self.bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
    }

    fn command(&mut self, value: u32) {
        let page = value & 0x3FF;
        match value >> 24 {
            0x3C => self.erase = Erase::All,
            0x4B => self.erase = Erase::Sector(page),
            0x78 => {
                let contents = &mut self.bytes[FLASH..];
                match std::mem::take(&mut self.erase) {
                    Erase::Nothing => return,
                    Erase::All => contents.fill(0xFF),
                    Erase::Sector(page) => {
                        let at = page as usize * PAGE / SECTOR * SECTOR;
                        contents[at..at + SECTOR].fill(0xFF);
                    }
                }
                self.view = View::Status;
            }
            0xB4 => self.view = View::Page,
            0xA5 => {
                let at = FLASH + page as usize * PAGE;
                for (n, byte) in self.page.iter().enumerate() {
                    // Only erasing brings bits back to 1.
                    self.bytes[at + (n ^ 3)] &= byte;
                }
                self.page = [0xFF; PAGE];
                self.view = View::Status;
            }
            0xD2 => self.view = View::Status,
            0xE1 => self.view = View::Chip,
            0xF0 => self.view = View::Contents,
            _ => {}
        }
    }
}

/// An empty file system, as the console's system software makes it: four copies of an
/// identification, and two of the table that says which of the 128 pages are in use.
fn format_pak(pak: &mut [u8; PAK]) {
    pak.fill(0);
    for at in [0x20, 0x60, 0x80, 0xC0] {
        // One bank of memory; then the sum of all before it, and its opposite.
        pak[at + 25] = 1;
        pak[at + 26] = 1;
        pak[at + 28..at + 32].copy_from_slice(&[0x01, 0x01, 0xFE, 0xF1]);
    }
    for table in [0x100, 0x200] {
        let mut sum = 0u8;
        // The first five are taken by all this.
        for page in 5..128 {
            pak[table + page * 2 + 1] = 3;
            sum = sum.wrapping_add(3);
        }
        pak[table + 1] = sum;
    }
}

impl StateItem for Saves {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("saves", &mut Bytes(&mut self.bytes[..]));
        let mut view = self.view as u8;
        let (mut erase, mut sector) = match self.erase {
            Erase::Nothing => (0u8, 0),
            Erase::All => (1, 0),
            Erase::Sector(page) => (2, page),
        };
        fields!(codec, self, is_flash, page);
        codec.field("view", &mut view);
        codec.field("erase", &mut erase);
        codec.field("sector", &mut sector);
        self.view = match view {
            0 => View::Contents,
            1 => View::Status,
            2 => View::Chip,
            _ => View::Page,
        };
        self.erase = match erase {
            0 => Erase::Nothing,
            1 => Erase::All,
            _ => Erase::Sector(sector & 0x3FF),
        };
    }
}
