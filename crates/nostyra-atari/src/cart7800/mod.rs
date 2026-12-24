//! The 7800's memory: RAM, and the program with whatever else is in the cartridge.
//!
//! Everything is in one block, and a table says where each page of 256 bytes comes from. The
//! block begins with 64 KiB laid out as the processor sees them: achievements look there.

#[cfg(test)]
mod cart_tests;
pub mod header;

use header::{Board, Layout, Low};

const PAGE: usize = 0x100;
const BANK: usize = 0x4000;
/// The block that looks like the address space.
pub const VIEW: usize = 0x1_0000;
/// The console's own RAM within it.
const RAM: std::ops::Range<usize> = 0x1800..0x2800;

/// Marks pages in which a write does not simply change a byte.
const NOT_RAM: u32 = u32::MAX;

pub struct Memory {
    pub layout: Layout,
    /// The view, a second bank of RAM, the program, and a page of nothing.
    bytes: Vec<u8>,
    rom: usize,
    rom_size: usize,
    nothing: usize,
    read: [u32; 256],
    write: [u32; 256],
    /// The bank that is switched in.
    pub bank: u8,
    /// The view shows other banks than are switched in now.
    stale: bool,
}

impl Memory {
    pub fn new(rom: &[u8], layout: Layout) -> Self {
        let mut bytes = vec![0; VIEW];
        if layout.low == Low::BankedRam {
            bytes.resize(VIEW + BANK, 0);
        }
        let start = bytes.len();
        bytes.extend_from_slice(rom);
        let nothing = bytes.len();
        bytes.extend([0; PAGE + 4]);
        let mut memory = Self {
            layout,
            bytes,
            rom: start,
            rom_size: rom.len(),
            nothing,
            read: [nothing as u32; 256],
            write: [NOT_RAM; 256],
            bank: 0,
            stale: true,
        };
        memory.map_ram(0x1800, 0x1800, 0x1000);
        for mirror in [0x2800, 0x3000, 0x3800] {
            memory.map_ram(mirror, 0x2000, 0x800);
        }
        // But for the registers in them, the first two pages show RAM as well.
        memory.map_ram(0, 0x2000, 0x200);
        memory.map_banks();
        memory.show_banks();
        memory
    }

    pub fn reset(&mut self) {
        self.bank = 0;
        self.map_banks();
    }

    fn map_ram(&mut self, address: usize, place: usize, size: usize) {
        for at in (0..size).step_by(PAGE) {
            self.read[(address + at) / PAGE] = (place + at) as u32;
            self.write[(address + at) / PAGE] = (place + at) as u32;
        }
    }

    fn map_rom(&mut self, address: usize, size: usize, offset: usize) {
        for at in (0..size).step_by(PAGE) {
            self.read[(address + at) / PAGE] = (self.rom + (offset + at) % self.rom_size) as u32;
            self.write[(address + at) / PAGE] = NOT_RAM;
        }
    }

    fn map_banks(&mut self) {
        self.stale = true;
        let size = self.rom_size;
        let bank = usize::from(self.bank);
        match self.layout.board {
            Board::Flat => self.map_rom(VIEW - size, size, 0),
            Board::SuperGame => {
                let extra = if self.layout.low == Low::Extra {
                    BANK
                } else {
                    0
                };
                let banks = ((size - extra) / BANK).max(1);
                self.map_rom(0x8000, BANK, extra + bank % banks * BANK);
                self.map_rom(0xC000, BANK, size - BANK);
            }
            Board::Activision => {
                self.map_rom(0x4000, 0x2000, 0x1_A000);
                self.map_rom(0x6000, 0x2000, 0x1_8000);
                self.map_rom(0x8000, 0x2000, 0x1_E000);
                self.map_rom(0xA000, BANK, bank % 8 * BANK);
                self.map_rom(0xE000, 0x2000, 0x1_C000);
            }
            Board::Absolute => {
                self.map_rom(0x4000, BANK, bank % 2 * BANK);
                self.map_rom(0x8000, 0x8000, 0x8000);
            }
        }
        match self.layout.low {
            Low::Nothing => {}
            Low::Extra => self.map_rom(0x4000, BANK, 0),
            Low::LastButOne => self.map_rom(0x4000, BANK, size - 2 * BANK),
            Low::Ram => self.map_ram(0x4000, 0x4000, BANK),
            Low::BankedRam => {
                let second = self.bank & 0x20 != 0;
                self.map_ram(0x4000, if second { VIEW } else { 0x4000 }, BANK);
            }
            Low::MirroredRam => {
                self.map_ram(0x4000, 0x4000, 0x2000);
                self.map_ram(0x6000, 0x4000, 0x2000);
            }
        }
    }

    #[inline(always)]
    pub fn read(&self, address: u16) -> u8 {
        self.bytes[self.read[usize::from(address >> 8)] as usize + usize::from(address & 0xFF)]
    }

    /// Up to four bytes, the first lowest.
    #[inline(always)]
    pub fn read_four(&self, address: u16) -> u32 {
        let low = usize::from(address & 0xFF);
        if low <= PAGE - 4 {
            let at = self.read[usize::from(address >> 8)] as usize + low;
            if let Some(bytes) = self.bytes.get(at..at + 4) {
                return u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            }
        }
        (0..4).fold(0, |all, i| {
            all | u32::from(self.read(address.wrapping_add(i))) << (8 * i)
        })
    }

    /// RAM in the first two pages.
    #[inline(always)]
    pub fn low_ram(&mut self, address: u16) -> &mut u8 {
        &mut self.bytes[0x2000 | usize::from(address & 0x1FF)]
    }

    /// Writes RAM; elsewhere the cartridge may switch its banks.
    #[inline(always)]
    pub fn write(&mut self, address: u16, value: u8) {
        let page = self.write[usize::from(address >> 8)];
        if page == NOT_RAM {
            self.switch(address, value);
        } else {
            self.bytes[page as usize + usize::from(address & 0xFF)] = value;
        }
    }

    #[cold]
    fn switch(&mut self, address: u16, value: u8) {
        self.bank = match (self.layout.board, address) {
            (Board::SuperGame, 0x8000..=0xBFFF) => value,
            (Board::Activision, 0xFF80..=0xFF87) => address as u8 & 7,
            (Board::Absolute, 0x8000) if matches!(value, 1 | 2) => value - 1,
            _ => return,
        };
        self.map_banks();
    }

    /// Everything that a save state keeps: the console's RAM, then the cartridge's.
    pub fn ram(&mut self) -> [&mut [u8]; 3] {
        let size = match self.layout.low {
            Low::Ram | Low::BankedRam => BANK,
            Low::MirroredRam => BANK / 2,
            _ => 0,
        };
        let (view, rest) = self.bytes.split_at_mut(VIEW);
        let (console, cartridge) = view.split_at_mut(BANK);
        let second = if self.layout.low == Low::BankedRam {
            BANK
        } else {
            0
        };
        [
            &mut console[RAM],
            &mut cartridge[..size],
            &mut rest[..second],
        ]
    }

    pub fn repair(&mut self) {
        self.map_banks();
    }

    /// The address space, for achievements.
    pub fn view(&mut self) -> &mut [u8] {
        &mut self.bytes[..VIEW]
    }

    /// Brings the parts of the view that nothing is stored in up to date.
    pub fn finish_frame(&mut self) {
        for (from, to) in [
            (0x2040..0x2100, 0x40),
            (0x2140..0x2200, 0x140),
            (0x2000..0x2800, 0x2800),
        ] {
            self.bytes.copy_within(from, to);
        }
        if self.stale {
            self.show_banks();
        }
    }

    fn show_banks(&mut self) {
        self.stale = false;
        for page in 0x40..0x100 {
            let place = self.read[page] as usize;
            if place >= self.rom && place != self.nothing {
                self.bytes.copy_within(place..place + PAGE, page * PAGE);
            }
        }
    }
}
