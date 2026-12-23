//! What the SA-1's two processors see: ROM banking, shared RAM windows, write protection.

use crate::chips::sa1::Sa1;
use crate::memory_map::{MemoryMap, CHIP_RAM_AT, PAGE, SRAM_AT};

/// The chip's 2 KiB of fast internal RAM.
const IRAM_MASK: usize = 0x7FF;
/// Clocks per access: 10.74 MHz for ROM and internal RAM, half that for BW-RAM.
const FAST: u32 = 2;
const RAM: u32 = 4;
/// Pixels in the bitmap view of BW-RAM.
const BITMAP_AREA: u32 = 0x60_0000;

/// Offset inside BW-RAM of an address in the $6000-$7FFF window.
fn window_offset(address: u32, block: u8) -> usize {
    usize::from(block) << 13 | address as usize & 0x1FFF
}

fn is_system(address: u32) -> bool {
    address & 0x40_8000 == 0
}

impl Sa1 {
    pub(super) fn map_all(&mut self, snes: &mut MemoryMap) {
        // Everything both sides share goes through the register path on the SNES side.
        for bank in 0..0x40 {
            for page in [2, 3, 6, 7] {
                snes.unmap_page(bank * 16 + page);
                snes.unmap_page((bank | 0x80) * 16 + page);
            }
        }
        for page in 0x400..0x7E0 {
            snes.unmap_page(page);
        }
        self.map_rom(snes);
        self.map_ram();
    }

    pub(super) fn map_rom(&mut self, snes: &mut MemoryMap) {
        for (quarter, &bank) in self.bus.rom_banks.iter().enumerate() {
            let megabyte = usize::from(bank & 7) << 20;
            // The small banks show the quarter's own megabyte unless told to follow.
            let small = if bank & 0x80 != 0 {
                megabyte
            } else {
                quarter << 20
            };
            for page in 0..0x100 {
                let at = 0xC00 + quarter * 0x100 + page;
                snes.map_rom_page(at, megabyte + page * PAGE, snes.rom_clocks(at));
                self.map.map_rom_page(at, megabyte + page * PAGE, FAST);
            }
            for bank in 0..0x20 {
                for page in 0..8 {
                    let at = [0x000, 0x200, 0x800, 0xA00][quarter] + bank * 16 + 8 + page;
                    let offset = small + bank * 0x8000 + page * PAGE;
                    snes.map_rom_page(at, offset, snes.rom_clocks(at));
                    self.map.map_rom_page(at, offset, FAST);
                }
            }
        }
        self.idle.dirty = true;
    }

    /// Maps RAM on the SA-1 side. Write-protected pages take the slow path, which checks.
    pub(super) fn map_ram(&mut self) {
        let iram_open = self.bus.iram_writable == 0xFF;
        for bank in 0..0x40 {
            for page in [0, 3] {
                for bank in [bank, bank | 0x80] {
                    self.map
                        .map_ram_page(bank * 16 + page, CHIP_RAM_AT, FAST, iram_open);
                }
            }
        }
        if self.map.sram_size >= PAGE {
            for page in 0..0x100 {
                let at = SRAM_AT + page * PAGE % self.map.sram_size;
                self.map
                    .map_ram_page(0x400 + page, at, RAM, self.ram_open());
            }
        }
        self.map_window();
    }

    fn ram_open(&self) -> bool {
        self.bus.ram_unlocked || self.bus.snes_ram_unlocked
    }

    pub(super) fn map_window(&mut self) {
        let linear = self.bus.window & 0x80 == 0 && self.map.sram_size >= PAGE;
        for bank in (0..0x40).chain(0x80..0xC0) {
            for page in [6, 7] {
                let at = bank * 16 + page;
                if linear {
                    let offset = window_offset(page as u32 * PAGE as u32, self.bus.window & 0x1F);
                    let memory = SRAM_AT + offset % self.map.sram_size;
                    self.map.map_ram_page(at, memory, RAM, self.ram_open());
                } else {
                    self.map.unmap_page(at);
                }
            }
        }
    }

    fn may_write_ram(&self, offset: usize) -> bool {
        self.ram_open() || offset >= 0x100 << self.bus.protected_size
    }

    /// Pixel position of an address in the bitmap view, if it is one.
    fn bitmap_pixel(&self, address: u32) -> Option<u32> {
        if (BITMAP_AREA..0x70_0000).contains(&address) {
            Some(address - BITMAP_AREA)
        } else if is_system(address) && address & 0xE000 == 0x6000 && self.bus.window & 0x80 != 0 {
            Some(window_offset(address, self.bus.window & 0x7F) as u32)
        } else {
            None
        }
    }

    /// Byte offset in BW-RAM, shift and mask of a bitmap pixel.
    fn pixel_field(&self, pixel: u32) -> (usize, u32, u8) {
        if self.bus.two_bit_pixels {
            ((pixel >> 2) as usize, (pixel & 3) * 2, 0x03)
        } else {
            ((pixel >> 1) as usize, (pixel & 1) * 4, 0x0F)
        }
    }

    pub(super) fn read_memory(&mut self, address: u32) -> u8 {
        let page = self.map.read[(address >> 12) as usize & 0xFFF];
        if page & crate::memory_map::SLOW_PAGE == 0 {
            return self.map.peek(address);
        }
        if is_system(address) && address & 0xFE00 == 0x2200 {
            return self.read_register(address as u16);
        }
        let size = self.map.sram_size;
        match self.bitmap_pixel(address) {
            Some(pixel) if size > 0 => {
                let (at, shift, mask) = self.pixel_field(pixel);
                self.map.data[SRAM_AT + (at & (size - 1))] >> shift & mask
            }
            _ => (address >> 8) as u8,
        }
    }

    pub(super) fn write_memory(&mut self, address: u32, value: u8) {
        if is_system(address) {
            match address & 0xFFFF {
                0x2200..=0x23FF => return self.write_register(address as u16, value),
                0x0000..=0x07FF | 0x3000..=0x37FF => {
                    return self.write_iram(address, value, self.bus.iram_writable);
                }
                _ => {}
            }
        }
        let size = self.map.sram_size;
        if size == 0 {
            return;
        }
        if let Some(pixel) = self.bitmap_pixel(address) {
            let (at, shift, mask) = self.pixel_field(pixel);
            let cell = &mut self.map.data[SRAM_AT + (at & (size - 1))];
            *cell = *cell & !(mask << shift) | (value & mask) << shift;
        } else if address & 0xF0_0000 == 0x40_0000 {
            self.write_ram(address as usize & 0x3_FFFF, value);
        } else if is_system(address) && address & 0xE000 == 0x6000 {
            self.write_ram(window_offset(address, self.bus.window & 0x1F), value);
        }
    }

    fn write_ram(&mut self, offset: usize, value: u8) {
        if self.map.sram_size > 0 && self.may_write_ram(offset) {
            self.map.data[SRAM_AT + (offset & (self.map.sram_size - 1))] = value;
        }
    }

    fn write_iram(&mut self, address: u32, value: u8, writable: u8) {
        if writable >> (address >> 8 & 7) & 1 != 0 {
            self.map.data[CHIP_RAM_AT + (address as usize & IRAM_MASK)] = value;
        }
    }

    /// Where a SNES address lands in the shared RAM.
    fn shared_offset(&self, address: u32) -> Option<usize> {
        let size = self.map.sram_size;
        if is_system(address) {
            match address & 0xFFFF {
                0x3000..=0x37FF => return Some(CHIP_RAM_AT + (address as usize & IRAM_MASK)),
                0x6000..=0x7FFF if size > 0 => {
                    let offset = window_offset(address, self.bus.snes_window);
                    return Some(SRAM_AT + (offset & (size - 1)));
                }
                _ => return None,
            }
        }
        (address & 0xF0_0000 == 0x40_0000 && size > 0)
            .then(|| SRAM_AT + (address as usize & 0x3_FFFF & (size - 1)))
    }

    /// Shared RAM or a register read by the SNES.
    pub fn read_from_snes(&self, snes: &MemoryMap, address: u32) -> Option<u8> {
        if is_system(address) && address & 0xFF00 == 0x2300 {
            return self.read_snes_register(address as u16);
        }
        self.shared_offset(address).map(|at| snes.data[at])
    }

    /// Shared RAM or a register written by the SNES.
    pub fn write_from_snes(&mut self, snes: &mut MemoryMap, address: u32, value: u8) -> bool {
        if is_system(address) && address & 0xFF00 == 0x2200 {
            self.write_snes_register(snes, address as u16, value);
            return true;
        }
        let Some(at) = self.shared_offset(address) else {
            return false;
        };
        let allowed = if at >= CHIP_RAM_AT {
            self.bus.snes_iram_writable >> (address >> 8 & 7) & 1 != 0
        } else {
            self.may_write_ram(at - SRAM_AT)
        };
        if allowed {
            self.idle.dirty = true;
            snes.data[at] = value;
        }
        true
    }
}
