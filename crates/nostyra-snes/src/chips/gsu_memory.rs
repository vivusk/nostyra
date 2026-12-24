//! GSU memory access: instruction cache, ROM read-ahead and buffered RAM writes.

use crate::chips::gsu::{Gsu, Memory};
use crate::memory_map::{MEMORY_SIZE, SRAM_AT};

/// Banks from here on are cartridge RAM.
pub(super) const FIRST_RAM_BANK: u8 = 0x60;

impl Gsu {
    /// Fetches the byte at R15 into the pipeline.
    #[inline(always)]
    pub(super) fn fetch(&mut self, memory: &Memory) {
        let pc = self.r[15];
        let at = usize::from(pc.wrapping_sub(self.cache_base));
        if at < 512 && self.cache_valid >> (at >> 4) & 1 != 0 {
            self.clock += self.cycle;
            self.pipeline = self.cache[usize::from(pc) & 0x1FF];
        } else {
            self.pipeline = self.fetch_uncached(memory, pc, at < 512);
        }
    }

    #[cold]
    #[inline(never)]
    fn fetch_uncached(&mut self, memory: &Memory, pc: u16, cacheable: bool) -> u8 {
        if self.program_bank < FIRST_RAM_BANK {
            self.clock = self.clock.max(self.rom_ready);
        } else {
            self.clock = self.clock.max(self.ram_ready);
        }
        if !cacheable {
            self.clock += self.access;
            return self.code_byte(memory, pc);
        }
        let start = pc & !15;
        for i in 0..16 {
            self.cache[usize::from(start | i) & 0x1FF] = self.code_byte(memory, start | i);
        }
        let line = pc.wrapping_sub(self.cache_base) >> 4;
        self.cache_valid |= 1 << line;
        self.clock += self.access * 16;
        self.cache[usize::from(pc) & 0x1FF]
    }

    fn code_byte(&self, memory: &Memory, address: u16) -> u8 {
        if self.program_bank < FIRST_RAM_BANK {
            return self.rom_byte(memory, self.program_bank, address);
        }
        let offset = usize::from(self.program_bank & 1) << 16 | usize::from(address);
        memory[(SRAM_AT + (offset & self.ram_mask)) & (MEMORY_SIZE - 1)]
    }

    /// The bytes after an opcode move through the pipeline like instructions do.
    #[inline(always)]
    pub(super) fn operand(&mut self, memory: &Memory) -> u8 {
        let byte = self.pipeline;
        self.r[15] = self.next_pc;
        self.next_pc = self.next_pc.wrapping_add(1);
        self.fetch(memory);
        byte
    }

    /// CACHE and LJMP: code from here on goes through the cache.
    pub(super) fn set_cache_base(&mut self, address: u16) {
        self.cache_base = address & 0xFFF0;
        self.empty_cache();
    }

    pub(super) fn empty_cache(&mut self) {
        self.cache_valid = 0;
        self.cache_uploaded = false;
    }

    /// Any write to R14 starts reading the ROM byte it points at.
    pub(super) fn load_rom_buffer(&mut self, memory: &Memory) {
        self.clock = self.clock.max(self.rom_ready);
        self.rom_buffer = self.rom_byte(memory, self.rom_bank, self.r[14]);
        self.rom_ready = self.clock + self.access;
    }

    #[inline(always)]
    pub(super) fn wait_for_rom(&mut self) {
        self.clock = self.clock.max(self.rom_ready);
    }

    #[inline(always)]
    pub(super) fn wait_for_ram(&mut self) {
        self.clock = self.clock.max(self.ram_ready);
    }

    /// Words at odd addresses keep their low byte there and the high byte one below.
    #[inline(always)]
    pub(super) fn load_word(&mut self, memory: &Memory, address: u16) -> u16 {
        let low = self.load_byte(memory, address);
        self.clock += self.access;
        low | u16::from(memory[self.ram_at(address ^ 1)]) << 8
    }

    #[inline(always)]
    pub(super) fn load_byte(&mut self, memory: &Memory, address: u16) -> u16 {
        self.ram_address = address;
        self.wait_for_ram();
        self.clock += self.access;
        u16::from(memory[self.ram_at(address)])
    }

    #[inline(always)]
    pub(super) fn store_byte(&mut self, memory: &mut Memory, address: u16, value: u8) {
        self.wait_for_ram();
        memory[self.ram_at(address)] = value;
        self.ram_ready = self.clock + self.access;
    }

    #[inline(always)]
    pub(super) fn store_word(&mut self, memory: &mut Memory, address: u16, value: u16) {
        self.store_byte(memory, address, value as u8);
        self.store_byte(memory, address ^ 1, (value >> 8) as u8);
    }
}
