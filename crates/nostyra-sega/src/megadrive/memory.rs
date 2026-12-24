//! Work memory and cartridge of the Mega Drive.

use nostyra_core_kit::StateCodec;

use super::boards::Board;
use super::eeprom::{Eeprom, Wiring};
use crate::cartridge8::used_part;
use crate::svp::Svp;

/// Work memory.
const RAM: usize = 0x1_0000;
const BLOCK: usize = 0x1_0000;
/// In the map: not plain memory.
const DEVICE: u32 = u32::MAX;
/// Battery memory lies here, unless the header says otherwise.
const SAVE: u32 = 0x20_0000;
pub const MAX_BATTERY: usize = 0x1_0000;
/// Cartridges with more than this switch banks.
const ADDRESSABLE: usize = 0x40_0000;
const BANK_BLOCKS: usize = 8;

/// The cartridge's battery memory. It always fills a whole block, like in Genesis Plus GX,
/// so that both read each other's files.
struct SaveMemory {
    data: Vec<u8>,
    place: Place,
}

enum Place {
    /// In this block of the address space.
    Block(u32),
    Serial(Eeprom),
}

pub struct Memory16 {
    /// Work memory, then the cartridge. Words have their low byte first, which is how
    /// frontends expect work memory.
    data: Vec<u8>,
    /// Where each 64 KiB of the address space start in `data`.
    map: [u32; 256],
    /// Blocks of the cartridge, a power of two.
    rom_blocks: usize,
    save: Option<SaveMemory>,
    /// Two more controllers are connected to the cartridge, and the line that switches
    /// their buttons.
    pub j_cart: bool,
    j_cart_line: bool,
    /// Virtua Racing's chip answers above the ROM.
    svp: bool,
    /// Register A130F1: battery memory instead of ROM, and whether it is read only.
    save_control: u8,
    /// For cartridges that switch banks of 512 KiB.
    banks: [u8; 8],
    switches: bool,
}

impl Memory16 {
    pub fn new(rom: &[u8]) -> Self {
        let blocks = rom.len().div_ceil(BLOCK).max(1);
        let rom_blocks = blocks.next_power_of_two();
        let mut data = vec![0; RAM + rom_blocks * BLOCK];
        // A size in between: the last part repeats.
        for block in 0..rom_blocks {
            let from = if block < blocks {
                block
            } else {
                let half = rom_blocks / 2;
                let rest = (blocks - half).next_power_of_two();
                half + (block - half) % rest
            };
            let source = rom.get(from * BLOCK..).unwrap_or_default();
            let target = &mut data[RAM + block * BLOCK..][..BLOCK];
            for (at, &byte) in source.iter().take(BLOCK).enumerate() {
                target[at ^ 1] = byte;
            }
        }
        let save = SaveMemory::of_cartridge(rom);
        let hidden = match &save {
            Some(save) => match &save.place {
                Place::Block(block) => (*block as usize) * BLOCK < rom.len(),
                Place::Serial(chip) => {
                    chip.kind.wiring == Wiring::Split && rom.len() > SAVE as usize
                }
            },
            None => false,
        };
        let mut memory = Self {
            data,
            map: [DEVICE; 256],
            rom_blocks,
            save,
            j_cart: Board::of_cartridge(rom).j_cart,
            j_cart_line: true,
            svp: Svp::is_wanted(rom),
            save_control: if hidden { 0 } else { 1 },
            banks: [0, 1, 2, 3, 4, 5, 6, 7],
            switches: rom.len() > ADDRESSABLE,
        };
        memory.update_map();
        memory
    }

    pub fn reset(&mut self) {
        self.banks = [0, 1, 2, 3, 4, 5, 6, 7];
        self.update_map();
    }

    fn update_map(&mut self) {
        for (block, place) in self.map.iter_mut().enumerate() {
            *place = match block {
                0..0x40 => {
                    let bank = usize::from(self.banks[block / BANK_BLOCKS]);
                    let from = (bank * BANK_BLOCKS + block % BANK_BLOCKS) % self.rom_blocks;
                    (RAM + from * BLOCK) as u32
                }
                0xE0.. => 0,
                _ => DEVICE,
            };
        }
        let on = self.save_control & 1 != 0;
        let devices = match self.save.as_ref().map(|save| &save.place) {
            Some(&Place::Block(block)) if on => block as usize..block as usize + 1,
            Some(Place::Serial(chip)) => match chip.kind.wiring {
                Wiring::Split if on => 0x20..0x21,
                Wiring::Split => 0..0,
                Wiring::Codemasters => 0x38..0x40,
                _ => 0x20..0x40,
            },
            _ => 0..0,
        };
        self.map[devices].fill(DEVICE);
        if self.j_cart {
            self.map[0x38..0x40].fill(DEVICE);
        }
        if self.svp {
            self.map[0x30..0x40].fill(DEVICE);
        }
    }

    /// Place in `data` of a word in plain memory.
    #[inline]
    fn place(&self, address: u32) -> Option<usize> {
        let base = self.map[(address >> 16 & 0xFF) as usize];
        (base != DEVICE).then_some(base as usize | (address & 0xFFFE) as usize)
    }

    /// `None` if there is no plain memory.
    #[inline]
    pub fn read16(&self, address: u32) -> Option<u16> {
        let place = self.place(address)?;
        let word = self.data.get(place..)?.first_chunk()?;
        Some(u16::from_le_bytes(*word))
    }

    #[inline]
    pub fn read8(&self, address: u32) -> Option<u8> {
        let place = self.place(address)?;
        self.data.get(place | (address as usize & 1 ^ 1)).copied()
    }

    #[inline]
    pub fn is_ram(address: u32) -> bool {
        address & 0xE0_0000 == 0xE0_0000
    }

    /// Returns whether anything changed.
    #[inline]
    pub fn write_ram16(&mut self, address: u32, value: u16) -> bool {
        let place = (address & 0xFFFE) as usize;
        let cell = &mut self.data[place..place + 2];
        let new = value.to_le_bytes();
        let changed = *cell != new;
        cell.copy_from_slice(&new);
        changed
    }

    #[inline]
    pub fn write_ram8(&mut self, address: u32, value: u8) -> bool {
        let cell = &mut self.data[(address & 0xFFFF) as usize ^ 1];
        std::mem::replace(cell, value) != value
    }

    /// Everything in the cartridge that is not plain memory.
    pub fn read_cartridge8(&self, address: u32) -> u8 {
        if address >= 0x40_0000 {
            return 0xFF;
        }
        let block = address >> 16;
        if self.map[block as usize] == DEVICE {
            match &self.save {
                Some(SaveMemory {
                    data,
                    place: Place::Block(own),
                }) if *own == block => return data[(address & 0xFFFF) as usize],
                Some(SaveMemory {
                    place: Place::Serial(chip),
                    ..
                }) if address & 1 != 0 => return chip.read(),
                // Only a J-Cart's ports are here, and nothing answers in bit 7.
                _ => return if address & 1 != 0 { 0x80 } else { 0 },
            }
        }
        let from = address as usize % (self.rom_blocks * BLOCK);
        self.data[RAM + (from ^ 1)]
    }

    /// Whether the controllers on the cartridge are read here.
    pub fn is_j_cart(&self, address: u32) -> bool {
        self.j_cart && address >> 19 == 0x38 >> 3
    }

    pub fn j_cart_line(&self) -> bool {
        self.j_cart_line
    }

    pub fn write_cartridge8(&mut self, address: u32, value: u8) {
        if self.is_j_cart(address) {
            self.j_cart_line = value & 1 != 0;
        }
        let Some(save) = &mut self.save else {
            return;
        };
        match &mut save.place {
            Place::Block(block) => {
                if self.save_control & 3 == 1 && address >> 16 == *block {
                    save.data[(address & 0xFFFF) as usize] = value;
                }
            }
            Place::Serial(chip) => chip.write(address, value, &mut save.data),
        }
    }

    /// The registers from A130F0 on.
    pub fn write_control(&mut self, address: u32, value: u8) {
        match address & 0xFF {
            0xF1 => self.save_control = value & 3,
            register @ 0xF3..=0xFF if register & 1 != 0 && self.switches => {
                self.banks[(register >> 1 & 7) as usize] = value & 0x3F;
            }
            _ => return,
        }
        self.update_map();
    }

    pub fn work_ram(&mut self) -> &mut [u8] {
        &mut self.data[..RAM]
    }

    /// Once the game runs, only the part up to the last byte that is not FF: that is the
    /// `.srm` file Genesis Plus GX writes, too.
    pub fn battery_ram(&mut self, running: bool) -> &mut [u8] {
        let Some(save) = &mut self.save else {
            return &mut [];
        };
        let size = if running {
            used_part(&save.data)
        } else {
            MAX_BATTERY
        };
        &mut save.data[..size]
    }

    pub fn battery_ram_size(&self) -> usize {
        self.save.as_ref().map_or(0, |_| MAX_BATTERY)
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        codec.bytes(&mut self.data[..RAM]);
        codec.field("save_control", &mut self.save_control);
        codec.field("banks", &mut self.banks);
        let save = self.save.as_mut().map(|save| &mut save.data[..]);
        codec.battery_ram(save.unwrap_or_default(), battery_ram);
        if self.j_cart {
            codec.field("j_cart_line", &mut self.j_cart_line);
        }
        if let Some(Place::Serial(chip)) = self.save.as_mut().map(|save| &mut save.place) {
            codec.field("eeprom", chip);
            chip.limit();
        }
        if codec.is_loading() {
            self.update_map();
        }
    }
}

impl SaveMemory {
    /// What the cartridge's header says about it. Small cartridges may have some without
    /// saying so.
    fn of_cartridge(rom: &[u8]) -> Option<Self> {
        let board = Board::of_cartridge(rom);
        if board.no_battery {
            return None;
        }
        if let Some(kind) = board.eeprom {
            return Some(Self {
                data: vec![0xFF; MAX_BATTERY],
                place: Place::Serial(Eeprom::new(kind)),
            });
        }
        let block = if rom.get(0x1B0..0x1B2)? == b"RA" {
            let start = rom.get(0x1B4..0x1B8)?.first_chunk()?;
            u32::from_be_bytes(*start) >> 16
        } else if rom.len() <= SAVE as usize {
            SAVE >> 16
        } else {
            return None;
        };
        (SAVE >> 16..0x40).contains(&block).then(|| Self {
            data: vec![0xFF; MAX_BATTERY],
            place: Place::Block(block),
        })
    }
}
