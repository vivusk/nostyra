//! What the CPU sees where. Everything it can read without side effects lies in one block;
//! a table says where in it each 2 KiB of the address space is.

use crate::banks::{Banks, PRG_PAGES, UNMAPPED_PAGE, WATCHED, WRITABLE};

const PAGE: usize = 0x2000;
/// Beyond any block, and far enough from the end of the numbers to add to.
const UNMAPPED: u32 = 0x8000_0000;
/// Console RAM.
pub const WORK_RAM: usize = 0x800;

pub struct MemoryMap {
    /// Console RAM, then the cartridge's RAM (what the battery keeps comes first), then its
    /// ROM, in pages of 8 KiB.
    memory: Box<[u8]>,
    read: [u32; 32],
    write: [u32; 32],
    /// The 8 KiB pages from 0x6000 on, as the board set them.
    pages: [u32; PRG_PAGES],
    battery: usize,
    ram_end: usize,
}

impl MemoryMap {
    pub fn new(prg: &[u8], battery: usize, work: usize) -> Self {
        let ram_pages = (battery + work).div_ceil(PAGE);
        let rom_pages = prg.len().div_ceil(PAGE);
        let ram_end = PAGE * (1 + ram_pages);
        let mut memory = vec![0; ram_end + PAGE * rom_pages].into_boxed_slice();
        // ROMs smaller than a page repeat in it.
        for part in memory[ram_end..].chunks_mut(prg.len()) {
            part.copy_from_slice(&prg[..part.len()]);
        }
        let mut map = Self {
            memory,
            read: [UNMAPPED; 32],
            write: [UNMAPPED; 32],
            pages: [UNMAPPED_PAGE; PRG_PAGES],
            battery,
            ram_end,
        };
        for i in 0..4 {
            (map.read[i], map.write[i]) = (0, 0);
        }
        map
    }

    pub fn ram_pages(&self) -> u32 {
        (self.ram_end / PAGE - 1) as u32
    }

    pub fn rom_pages(&self) -> u32 {
        ((self.memory.len() - self.ram_end) / PAGE) as u32
    }

    /// Takes over the board's pages.
    #[inline]
    pub fn install(&mut self, banks: &Banks) {
        if self.pages == banks.prg {
            return;
        }
        self.pages = banks.prg;
        for (slot, &page) in banks.prg.iter().enumerate() {
            let number = page & !(WRITABLE | WATCHED);
            for part in 0..4u32 {
                let at = if page == UNMAPPED_PAGE {
                    UNMAPPED
                } else {
                    number * PAGE as u32 + part * 0x800
                };
                let index = 12 + slot * 4 + part as usize;
                self.read[index] = at;
                self.write[index] = if page & WRITABLE != 0 { at } else { UNMAPPED };
            }
        }
    }

    /// `None` where reading is more than looking into memory.
    #[inline(always)]
    pub fn get(&self, address: u16) -> Option<u8> {
        let at = self.read[usize::from(address >> 11)] + u32::from(address & 0x7FF);
        self.memory.get(at as usize).copied()
    }

    #[inline(always)]
    pub fn get_mut(&mut self, address: u16) -> Option<&mut u8> {
        let at = self.write[usize::from(address >> 11)] + u32::from(address & 0x7FF);
        self.memory.get_mut(at as usize)
    }

    /// For boards that watch writes to their RAM.
    pub fn write_watched(&mut self, address: u16, value: u8) {
        let page = usize::from(address >> 13).checked_sub(3);
        let page = page.map_or(UNMAPPED_PAGE, |page| self.pages[page]);
        if page != UNMAPPED_PAGE && page & WATCHED != 0 {
            let at = self.read[usize::from(address >> 11)] + u32::from(address & 0x7FF);
            if let Some(byte) = self.memory.get_mut(at as usize) {
                *byte = value;
            }
        }
    }

    /// Four bytes from `pc` on, the first in the lowest bits.
    #[inline(always)]
    pub fn code(&self, pc: u16) -> u32 {
        let inside = u32::from(pc & 0x7FF);
        if inside <= 0x7FC {
            let at = (self.read[usize::from(pc >> 11)] + inside) as usize;
            if let Some(bytes) = self.memory.get(at..at + 4) {
                return u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            }
        }
        self.code_across_pages(pc)
    }

    #[cold]
    fn code_across_pages(&self, pc: u16) -> u32 {
        // Code where nothing is: the bus still holds the high byte of the address.
        u32::from_le_bytes(std::array::from_fn(|i| {
            let address = pc.wrapping_add(i as u16);
            self.get(address).unwrap_or((address >> 8) as u8)
        }))
    }

    #[inline(always)]
    pub fn zero_page(&self, address: u8) -> u8 {
        self.memory[usize::from(address)]
    }

    #[inline(always)]
    pub fn zero_page_mut(&mut self, address: u8) -> &mut u8 {
        &mut self.memory[usize::from(address)]
    }

    #[inline(always)]
    pub fn stack(&self, pointer: u8) -> u8 {
        self.memory[0x100 | usize::from(pointer)]
    }

    #[inline(always)]
    pub fn stack_mut(&mut self, pointer: u8) -> &mut u8 {
        &mut self.memory[0x100 | usize::from(pointer)]
    }

    pub fn work_ram(&mut self) -> &mut [u8] {
        &mut self.memory[..WORK_RAM]
    }

    pub fn battery_ram(&mut self) -> &mut [u8] {
        &mut self.memory[PAGE..PAGE + self.battery]
    }

    /// The first 8 KiB of cartridge RAM; empty without any.
    pub fn first_ram_page(&mut self) -> &mut [u8] {
        &mut self.memory[PAGE..self.ram_end.min(2 * PAGE)]
    }

    /// Cartridge RAM that the battery does not keep.
    pub fn other_ram(&mut self) -> &mut [u8] {
        &mut self.memory[PAGE + self.battery..self.ram_end]
    }
}
