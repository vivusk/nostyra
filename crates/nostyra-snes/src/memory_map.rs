//! CPU address space as two tables of 4 KiB pages over one flat memory block.
//!
//! WRAM, SRAM, chip RAM and ROM share a fixed 16 MiB array. A page entry packs the page's
//! offset (bits 12-23) with its access time (bits 0-3), so an ordinary access is one
//! table load and one array load whose index can never be out of bounds.

use crate::cartridge::{Cartridge, Mapping, MAX_SRAM};

/// Page needs the slow path (registers, small SRAM, open bus, writes to ROM).
pub const SLOW_PAGE: u32 = 0x800;
pub const MEMORY_SIZE: usize = 1 << 24;
pub const SRAM_AT: usize = 0x2_0000;
/// RAM inside cartridge chips.
pub const CHIP_RAM_AT: usize = SRAM_AT + MAX_SRAM;
pub const ROM_AT: usize = 0x8_0000;
pub const PAGE: usize = 0x1000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Special {
    None,
    Sram,
    Dsp(DspPort),
}

/// Registers of a DSP chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DspPort {
    Data,
    Status,
}

pub struct MemoryMap {
    pub data: Box<[u8; MEMORY_SIZE]>,
    pub read: Box<[u32; 4096]>,
    pub write: Box<[u32; 4096]>,
    /// Pages on the register path that are SRAM (which below 4 KiB mirrors inside a page)
    /// or a DSP chip's registers.
    special_pages: Box<[Special; 4096]>,
    pub sram_size: usize,
    pub rom_size: usize,
    /// Access time of ROM in banks $80-$FF, set by MEMSEL ($420D).
    fast_clocks: u32,
}

/// A zeroed array directly on the heap: 16 MiB would overflow the stack. The pages the
/// game never touches stay uncommitted.
fn zeroed<const N: usize>() -> Box<[u8; N]> {
    match vec![0u8; N].into_boxed_slice().try_into() {
        Ok(array) => array,
        Err(_) => unreachable!("the vector has exactly N bytes"),
    }
}

impl MemoryMap {
    /// A map with every page on the register path and no memory contents.
    pub fn empty(cart: &Cartridge) -> Self {
        Self {
            data: zeroed(),
            read: Box::new([SLOW_PAGE; 4096]),
            write: Box::new([SLOW_PAGE; 4096]),
            special_pages: Box::new([Special::None; 4096]),
            sram_size: cart.sram_size,
            rom_size: cart.rom.len(),
            fast_clocks: 8,
        }
    }

    pub fn new(cart: &Cartridge) -> Self {
        let mut map = Self::empty(cart);
        map.data[ROM_AT..ROM_AT + cart.rom.len()].copy_from_slice(&cart.rom);
        for bank in 0..0x100usize {
            for page in 0..16usize {
                map.map_page(cart, bank, page);
            }
        }
        map
    }

    fn map_page(&mut self, cart: &Cartridge, bank: usize, page: usize) {
        let at = bank << 4 | page;
        let half = bank & 0x7F;
        if bank == 0x7E || bank == 0x7F {
            self.map_ram(at, ((bank & 1) << 16) | (page * PAGE));
            return;
        }
        if half < 0x40 && page < 8 {
            if page < 2 {
                self.map_ram(at, page * PAGE);
            } else if page >= 6 && cart.mapping != Mapping::LoRom && half >= 0x20 {
                self.map_sram(at, ((half & 0x1F) << 13) | ((page & 1) * PAGE));
            }
            return;
        }
        let offset = match cart.mapping {
            Mapping::LoRom => {
                if half >= 0x70 && page < 8 && self.sram_size > 0 {
                    self.map_sram(at, ((half & 0x0F) << 15) | (page * PAGE));
                    return;
                }
                (half << 15) | ((page & 7) * PAGE)
            }
            Mapping::HiRom => ((half & 0x3F) << 16) | (page * PAGE),
            Mapping::ExHiRom => {
                let upper = if bank < 0x80 { 0x40_0000 } else { 0 };
                upper | (half & 0x3F) << 16 | (page * PAGE)
            }
        };
        let source = ROM_AT + mirror(offset, cart.rom.len());
        // A ROM that is not a multiple of 4 KiB is padded with zeros here.
        self.read[at] = (source & !(PAGE - 1)) as u32 | 8;
        self.write[at] = SLOW_PAGE | 8;
    }

    /// Points one 4 KiB page at a ROM offset; chips use it for their banking.
    pub fn map_rom_page(&mut self, page: usize, offset: usize, clocks: u32) {
        let source = ROM_AT + mirror(offset, self.rom_size);
        self.read[page] = (source & !(PAGE - 1)) as u32 | clocks;
        self.write[page] = SLOW_PAGE;
    }

    /// Points one 4 KiB page at RAM, optionally with writes on the register path.
    pub fn map_ram_page(&mut self, page: usize, at: usize, clocks: u32, writable: bool) {
        self.read[page] = at as u32 | clocks;
        self.write[page] = if writable {
            at as u32 | clocks
        } else {
            SLOW_PAGE
        };
    }

    /// Clocks of a ROM page of the main CPU.
    pub fn rom_clocks(&self, page: usize) -> u32 {
        if page >= 0x800 {
            self.fast_clocks
        } else {
            8
        }
    }

    /// Sends a page through the bus's register path.
    pub fn unmap_page(&mut self, page: usize) {
        self.read[page] = SLOW_PAGE | 8;
        self.write[page] = SLOW_PAGE | 8;
    }

    /// Puts a DSP chip's register on a page.
    pub fn map_dsp_page(&mut self, page: usize, port: DspPort) {
        self.unmap_page(page);
        self.special_pages[page] = Special::Dsp(port);
    }

    /// The DSP register at an address, if there is one.
    pub fn dsp_port(&self, address: u32) -> Option<DspPort> {
        match self.special_pages[(address >> 12) as usize & 0xFFF] {
            Special::Dsp(port) => Some(port),
            _ => None,
        }
    }

    /// Reads through the page table without side effects; registers read as zero.
    #[inline(always)]
    pub fn peek(&self, address: u32) -> u8 {
        let page = self.read[(address >> 12) as usize & 0xFFF];
        if page & SLOW_PAGE == 0 {
            self.data[(page & 0xFF_F000 | address & 0xFFF) as usize]
        } else {
            0
        }
    }

    fn map_ram(&mut self, at: usize, offset: usize) {
        self.read[at] = offset as u32 | 8;
        self.write[at] = offset as u32 | 8;
    }

    fn map_sram(&mut self, at: usize, offset: usize) {
        if self.sram_size == 0 {
            return;
        }
        if self.sram_size >= PAGE {
            self.map_ram(at, SRAM_AT + offset % self.sram_size);
        } else {
            self.special_pages[at] = Special::Sram;
        }
    }

    /// Offset in `data` of a small-SRAM address, if `addr` is one.
    pub fn small_sram(&self, addr: u32) -> Option<usize> {
        let page = (addr >> 12) as usize & 0xFFF;
        (self.special_pages[page] == Special::Sram)
            .then(|| SRAM_AT + (addr as usize & (self.sram_size - 1)))
    }

    /// MEMSEL: ROM in banks $80-$FF runs at 3.58 MHz instead of 2.68 MHz.
    pub fn set_fast_rom(&mut self, fast: bool) {
        let clocks = if fast { 6 } else { 8 };
        self.fast_clocks = clocks;
        for page in &mut self.read[0x800..] {
            if *page & SLOW_PAGE == 0 && (*page & 0xFF_F000) as usize >= ROM_AT {
                *page = *page & !0xF | clocks;
            }
        }
    }

    pub fn wram_mut(&mut self) -> &mut [u8] {
        &mut self.data[..SRAM_AT]
    }

    pub fn sram_mut(&mut self) -> &mut [u8] {
        &mut self.data[SRAM_AT..SRAM_AT + self.sram_size]
    }
}

/// Maps `offset` into a ROM of `size` bytes the way address lines do: the biggest power
/// of two is mapped straight, the remainder repeats to fill the rest.
pub fn mirror(offset: usize, size: usize) -> usize {
    let (mut offset, mut size, mut base) = (offset, size, 0);
    loop {
        if offset < size {
            return base + offset;
        }
        let low = 1 << size.ilog2();
        if low == size {
            return base + offset % size;
        }
        offset %= low * 2;
        if offset >= low {
            base += low;
            offset -= low;
            size -= low;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirrors_odd_rom_sizes_like_address_lines() {
        let mb = 1 << 20;
        assert_eq!(mirror(3 * mb + 5, 4 * mb), 3 * mb + 5);
        assert_eq!(mirror(3 * mb + 5, 3 * mb), 2 * mb + 5);
        assert_eq!(mirror(5 * mb + 5, 4 * mb), mb + 5);
        assert_eq!(mirror(mb + mb / 2 + 5, mb + mb / 2), mb + 5);
    }
}
