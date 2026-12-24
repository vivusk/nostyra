//! Which parts of the cartridge a board shows to the CPU and the PPU. A board writes down the
//! whole picture from its registers; the console finds out what changed.

use crate::cartridge::Mirroring;
use crate::ppu_tile_source::Source;

/// 0x6000 and the four pages of 8 KiB from 0x8000 on.
pub const PRG_PAGES: usize = 5;
pub const UNMAPPED_PAGE: u32 = u32::MAX >> 2;
/// The CPU may write to the page.
pub const WRITABLE: u32 = 1 << 31;
/// It may, but the board has to see it.
pub const WATCHED: u32 = 1 << 30;

/// Beyond all memory, which the PPU takes for its last page.
const UNMAPPED_CHR: u32 = 1 << 20;

/// Pages of 1 KiB in PPU memory: four nametables, then two for the MMC5, then CHR.
pub const EXTRA_RAM_PAGE: u32 = 4;
pub const FILL_PAGE: u32 = 5;
pub const FIRST_CHR_PAGE: u32 = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Banks {
    /// Page numbers in `MemoryMap`, with the flags above.
    pub prg: [u32; PRG_PAGES],
    /// Page numbers in PPU memory of the eight pattern banks, for the background and for
    /// sprites (they differ on the MMC5 only), and of the four nametables.
    pub chr: [u32; 8],
    pub sprite_chr: [u32; 8],
    pub nametables: [u32; 4],
    pub source: Source,
    pub size: Sizes,
}

/// How much there is of everything, in pages.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Sizes {
    pub prg_ram: u32,
    pub prg_rom: u32,
    pub chr_rom: u32,
    pub chr_ram: u32,
    pub mirroring: Mirroring,
}

impl Banks {
    pub fn new(size: Sizes) -> Self {
        let mut banks = Self {
            prg: [UNMAPPED_PAGE; PRG_PAGES],
            chr: [0; 8],
            sprite_chr: [0; 8],
            nametables: [0; 4],
            source: Source::Plain,
            size,
        };
        banks.ram(0);
        banks.prg32(0);
        banks.chr8(0);
        banks.mirror_as_wired();
        banks
    }

    /// Shows a bank of cartridge RAM at 0x6000, if there is any.
    pub fn ram(&mut self, bank: u32) {
        self.prg[0] = self.ram_page(bank);
    }

    pub fn ram_page(&self, bank: u32) -> u32 {
        match self.size.prg_ram {
            0 => UNMAPPED_PAGE,
            pages => (1 + bank % pages) | WRITABLE,
        }
    }

    /// The same, but the board also gets the writes.
    pub fn watched_ram(&mut self) {
        self.ram(0);
        if self.prg[0] != UNMAPPED_PAGE {
            self.prg[0] = self.prg[0] & !WRITABLE | WATCHED;
        }
    }

    /// A page of RAM, or the same page read-only.
    pub fn protected(&self, page: u32, protect: bool) -> u32 {
        if protect && page != UNMAPPED_PAGE {
            page & !WRITABLE
        } else {
            page
        }
    }

    pub fn no_ram(&mut self) {
        self.prg[0] = UNMAPPED_PAGE;
    }

    pub fn protect_ram(&mut self) {
        self.prg[0] = self.protected(self.prg[0], true);
    }

    /// Negative banks count from the end.
    pub fn rom_page(&self, bank: i32) -> u32 {
        1 + self.size.prg_ram + bank.rem_euclid(self.size.prg_rom as i32) as u32
    }

    /// 8 KiB of ROM at 0x8000, 0xA000, 0xC000 or 0xE000 (slot 0 to 3).
    pub fn prg8(&mut self, slot: usize, bank: i32) {
        self.prg[1 + slot] = self.rom_page(bank);
    }

    pub fn prg16(&mut self, slot: usize, bank: i32) {
        self.prg8(slot * 2, bank * 2);
        self.prg8(slot * 2 + 1, bank * 2 + 1);
    }

    pub fn prg32(&mut self, bank: i32) {
        self.prg16(0, bank * 2);
        self.prg16(1, bank * 2 + 1);
    }

    /// The page of a CHR bank: ROM if the cartridge has any, else RAM.
    pub fn chr_page(&self, bank: u32) -> u32 {
        if self.size.chr_rom > 0 {
            FIRST_CHR_PAGE + bank % self.size.chr_rom
        } else {
            self.chr_ram_page(bank)
        }
    }

    pub fn chr_ram_page(&self, bank: u32) -> u32 {
        FIRST_CHR_PAGE + self.size.chr_rom + bank % self.size.chr_ram.max(1)
    }

    pub fn set_chr(&mut self, slot: usize, page: u32) {
        self.chr[slot] = page;
        self.sprite_chr[slot] = page;
    }

    pub fn chr1(&mut self, slot: usize, bank: u32) {
        self.set_chr(slot, self.chr_page(bank));
    }

    pub fn chr2(&mut self, slot: usize, bank: u32) {
        for i in 0..2 {
            self.chr1(slot * 2 + i, bank * 2 + i as u32);
        }
    }

    pub fn chr4(&mut self, slot: usize, bank: u32) {
        for i in 0..4 {
            self.chr1(slot * 4 + i, bank * 4 + i as u32);
        }
    }

    pub fn chr8(&mut self, bank: u32) {
        for i in 0..8 {
            self.chr1(i, bank * 8 + i as u32);
        }
    }

    /// Nothing answers the PPU.
    pub fn no_chr(&mut self) {
        for slot in 0..8 {
            self.set_chr(slot, UNMAPPED_CHR);
        }
    }

    pub fn mirror_as_wired(&mut self) {
        self.nametables = match self.size.mirroring {
            Mirroring::Horizontal => [0, 0, 1, 1],
            Mirroring::Vertical => [0, 1, 0, 1],
            Mirroring::FourScreen => [0, 1, 2, 3],
        };
    }

    /// A cartridge with four screens has them whatever the board says.
    fn mirror(&mut self, pages: [u32; 4]) {
        if self.size.mirroring == Mirroring::FourScreen {
            self.mirror_as_wired();
        } else {
            self.nametables = pages;
        }
    }

    pub fn mirror_horizontally(&mut self, horizontally: bool) {
        self.mirror(if horizontally {
            [0, 0, 1, 1]
        } else {
            [0, 1, 0, 1]
        });
    }

    pub fn single_screen(&mut self, page: u32) {
        self.mirror([page; 4]);
    }

    /// Vertical, horizontal, only the first, only the second: the order most boards use.
    pub fn mirror_by_number(&mut self, number: u8) {
        match number & 3 {
            0 => self.mirror_horizontally(false),
            1 => self.mirror_horizontally(true),
            page => self.single_screen(u32::from(page) - 2),
        }
    }
}
