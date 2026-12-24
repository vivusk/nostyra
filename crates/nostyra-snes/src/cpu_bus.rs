//! The main CPU's view of the console: registers, cartridge chips, open bus.

use crate::console::{Console, SnesBus};
use crate::idle_loop::LoopSteps;
use crate::memory_map::SLOW_PAGE;
use crate::processor::{Bus, Processor};

impl Bus for SnesBus {
    const INTERNAL: i32 = 6;

    fn slow_clocks(address: u32) -> i32 {
        if address & 0x40_0000 != 0 || address & 0x8000 != 0 {
            return 8;
        }
        match address & 0xFFFF {
            0x4000..=0x41FF => 12,
            0x2000..=0x5FFF => 6,
            _ => 8,
        }
    }

    fn read(processor: &mut Processor<Self>, address: u32) -> u8 {
        processor.read_bus(address)
    }

    fn write(processor: &mut Processor<Self>, address: u32, value: u8) {
        processor.write_bus(address, value);
    }

    /// The DMA registers do not react to reads, and some programs really run from them.
    fn peek_code(processor: &mut Processor<Self>, address: u32) -> u8 {
        let register = address & 0x40_0000 == 0
            && matches!(address & 0xFFFF, 0x2000..=0x2FFF | 0x4000..=0x42FF);
        if register {
            (address >> 8) as u8
        } else {
            processor.read_bus(address)
        }
    }

    fn read_vector(processor: &mut Processor<Self>, vector: u16) -> u16 {
        let plain = processor.read16_bank0(vector);
        processor.chip_vector(vector).unwrap_or(plain)
    }

    fn wait_across_events(processor: &mut Processor<Self>, steps: &LoopSteps) {
        processor.pass_events(steps);
    }

    fn skip_polling(processor: &mut Processor<Self>) {
        processor.skip_polling();
    }
}

impl Console {
    /// Reads any address without bus timing (DMA charges its own).
    pub(crate) fn read_bus(&mut self, addr: u32) -> u8 {
        let page = self.map.read[(addr >> 12) as usize & 0xFFF];
        if page & SLOW_PAGE == 0 {
            return self.map.data[(page & 0xFF_F000 | addr & 0xFFF) as usize];
        }
        if addr & 0x40_0000 == 0 {
            match addr & 0xFFFF {
                0x2100..=0x21FF => return self.read_b_bus(addr as u8),
                0x4016..=0x43FF => return self.read_cpu_register(addr as u16),
                _ => {}
            }
        }
        if let Some(value) = self.read_chip(addr) {
            return value;
        }
        match self.map.small_sram(addr) {
            Some(at) => self.map.data[at],
            // Open bus: the last byte fetched was the operand's high byte.
            None => (addr >> 8) as u8,
        }
    }

    /// Writes any address without bus timing.
    pub(crate) fn write_bus(&mut self, addr: u32, value: u8) {
        let page = self.map.write[(addr >> 12) as usize & 0xFFF];
        if page & SLOW_PAGE == 0 {
            self.map.data[(page & 0xFF_F000 | addr & 0xFFF) as usize] = value;
            return;
        }
        if addr & 0x40_0000 == 0 {
            match addr & 0xFFFF {
                0x2100..=0x21FF => return self.write_b_bus(addr as u8, value),
                0x4016..=0x43FF => return self.write_cpu_register(addr as u16, value),
                _ => {}
            }
        }
        if self.write_chip(addr, value) {
            return;
        }
        if let Some(at) = self.map.small_sram(addr) {
            self.map.data[at] = value;
        }
    }
}
