//! General-purpose DMA and per-scanline HDMA.

use crate::chips::DmaSource;
use crate::console::Console;
use crate::memory_map::SLOW_PAGE;

/// B-bus register offsets of the eight transfer patterns.
const PATTERNS: [&[u8]; 8] = [
    &[0],
    &[0, 1],
    &[0, 0],
    &[0, 0, 1, 1],
    &[0, 1, 2, 3],
    &[0, 1, 0, 1],
    &[0, 0],
    &[0, 0, 1, 1],
];
/// Low byte of the VRAM data port.
const VRAM_DATA: u8 = 0x18;
const BYTE_CLOCKS: i32 = 8;

/// One channel's registers ($43x0-$43xF).
#[derive(Clone)]
pub struct DmaChannel {
    pub control: u8,
    pub b_address: u8,
    pub a_address: u16,
    pub a_bank: u8,
    /// Byte count, or the indirect address during HDMA.
    pub count: u16,
    pub indirect_bank: u8,
    pub table: u16,
    pub line_counter: u8,
    pub unused: u8,
    /// HDMA still has table entries this frame.
    pub active: bool,
    /// HDMA writes on the coming line.
    pub transfer: bool,
}

impl Default for DmaChannel {
    fn default() -> Self {
        Self {
            control: 0xFF,
            b_address: 0xFF,
            a_address: 0xFFFF,
            a_bank: 0xFF,
            count: 0xFFFF,
            indirect_bank: 0xFF,
            table: 0xFFFF,
            line_counter: 0xFF,
            unused: 0xFF,
            active: false,
            transfer: false,
        }
    }
}

impl DmaChannel {
    pub fn read(&self, register: u8) -> u8 {
        match register {
            0 => self.control,
            1 => self.b_address,
            2 => self.a_address as u8,
            3 => (self.a_address >> 8) as u8,
            4 => self.a_bank,
            5 => self.count as u8,
            6 => (self.count >> 8) as u8,
            7 => self.indirect_bank,
            8 => self.table as u8,
            9 => (self.table >> 8) as u8,
            0xA => self.line_counter,
            _ => self.unused,
        }
    }

    pub fn write(&mut self, register: u8, value: u8) {
        let low = |word: u16| word & 0xFF00 | u16::from(value);
        let high = |word: u16| word & 0xFF | u16::from(value) << 8;
        match register {
            0 => self.control = value,
            1 => self.b_address = value,
            2 => self.a_address = low(self.a_address),
            3 => self.a_address = high(self.a_address),
            4 => self.a_bank = value,
            5 => self.count = low(self.count),
            6 => self.count = high(self.count),
            7 => self.indirect_bank = value,
            8 => self.table = low(self.table),
            9 => self.table = high(self.table),
            0xA => self.line_counter = value,
            _ => self.unused = value,
        }
    }

    fn pattern(&self) -> &'static [u8] {
        PATTERNS[usize::from(self.control & 7)]
    }

    fn reads_b_bus(&self) -> bool {
        self.control & 0x80 != 0
    }

    fn indirect(&self) -> bool {
        self.control & 0x40 != 0
    }
}

impl Console {
    pub(crate) fn run_dma(&mut self, channels: u8) {
        self.clock += BYTE_CLOCKS;
        for index in (0..8).filter(|&i| channels >> i & 1 != 0) {
            self.clock += BYTE_CLOCKS;
            self.run_dma_channel(index);
        }
        // Lines may have passed: let the CPU loop take interrupts and replan.
        self.request_event_check();
    }

    fn run_dma_channel(&mut self, index: usize) {
        let channel = self.bus.dma[index].clone();
        let (pattern, to_cpu) = (channel.pattern(), channel.reads_b_bus());
        let bank = u32::from(channel.a_bank) << 16;
        let step: u16 = match channel.control >> 3 & 3 {
            0 => 1,
            2 => 0xFFFF,
            _ => 0,
        };
        let mut address = channel.a_address;
        let mut left = if channel.count == 0 {
            0x1_0000
        } else {
            u32::from(channel.count)
        };
        let mut chip_source = if to_cpu {
            None
        } else {
            self.chip_dma_source(index, bank | u32::from(address), left as usize)
        };
        // Bytes done, for the place in the pattern: its length is a power of two.
        let mut moved = 0;
        while left > 0 {
            // Bytes until the next scanline event; HDMA and drawing happen there.
            let room = (self.bus.line_event.at() - self.clock + BYTE_CLOCKS - 1) / BYTE_CLOCKS;
            let slice = left.min(room.max(1) as u32);
            // Nothing changes the PPU's settings before the slice is over.
            let tiles = pattern == [0, 1]
                && channel.b_address == VRAM_DATA
                && !to_cpu
                && self.bus.ppu.takes_words();
            let mut done = 0;
            if let Some(DmaSource::Sdd1(unpacked)) = chip_source.as_mut().filter(|_| tiles) {
                let bytes = unpacked.take(slice as usize);
                self.bus.ppu.write_vram_bytes(bytes, moved & 1 != 0);
                address = address.wrapping_add(step.wrapping_mul(slice as u16));
                moved += slice as usize;
                done = slice;
            }
            while tiles && chip_source.is_none() && step == 1 && done < slice {
                let high = moved & 1 != 0;
                let copied = self.upload_tiles(bank | u32::from(address), slice - done, high);
                if copied == 0 {
                    break;
                }
                address = address.wrapping_add(copied as u16);
                moved += copied as usize;
                done += copied;
            }
            for _ in done..slice {
                let offset = pattern[moved & (pattern.len() - 1)];
                let register = channel.b_address.wrapping_add(offset);
                moved += 1;
                if let Some(source) = &mut chip_source {
                    let value = source.next(&self.map);
                    if tiles {
                        self.bus.ppu.write_vram_word(register, value);
                    } else {
                        self.write_b_bus(register, value);
                    }
                } else if tiles {
                    let value = self.read_a_bus(bank | u32::from(address));
                    self.bus.ppu.write_vram_word(register, value);
                } else {
                    self.transfer(bank | u32::from(address), register, to_cpu);
                }
                address = address.wrapping_add(step);
            }
            self.clock += slice as i32 * BYTE_CLOCKS;
            left -= slice;
            self.run_events();
        }
        if let Some(source) = chip_source {
            self.finish_chip_dma(source);
        }
        self.bus.dma[index].a_address = address;
        self.bus.dma[index].count = 0;
    }

    /// Copies tile data straight from memory to VRAM, up to `most` bytes or the end of the
    /// page. Returns how many: 0 if the address needs the register path.
    fn upload_tiles(&mut self, source: u32, most: u32, high: bool) -> u32 {
        let page = self.map.read[(source >> 12) as usize & 0xFFF];
        if page & SLOW_PAGE != 0 {
            return 0;
        }
        let offset = source & 0xFFF;
        let count = most.min(0x1000 - offset);
        let at = (page & 0xFF_F000 | offset) as usize;
        let Some(bytes) = self.map.data.get(at..at + count as usize) else {
            return 0;
        };
        self.bus.ppu.write_vram_bytes(bytes, high);
        count
    }

    #[inline(always)]
    fn transfer(&mut self, a_address: u32, register: u8, to_cpu: bool) {
        if to_cpu {
            let value = self.read_b_bus(register);
            self.write_a_bus(a_address, value);
        } else {
            let value = self.read_a_bus(a_address);
            self.write_b_bus(register, value);
        }
    }

    /// The A bus cannot see the B bus or the DMA registers themselves.
    fn reaches_registers(address: u32) -> bool {
        address & 0x40_0000 == 0 && matches!(address & 0xFFFF, 0x2100..=0x21FF | 0x4000..=0x43FF)
    }

    #[inline(always)]
    fn read_a_bus(&mut self, address: u32) -> u8 {
        if Self::reaches_registers(address) {
            0
        } else {
            self.read_bus(address)
        }
    }

    fn write_a_bus(&mut self, address: u32, value: u8) {
        if !Self::reaches_registers(address) {
            self.write_bus(address, value);
        }
    }

    /// Top of the frame: every enabled channel loads its first table entry.
    pub(crate) fn start_hdma(&mut self) {
        for index in 0..8 {
            let enabled = self.bus.io.hdma_enabled >> index & 1 != 0;
            // Every channel becomes ready, not only the enabled ones: Yoshi's Island sets up
            // its table registers by hand and enables them some lines into the frame.
            self.bus.dma[index].active = true;
            self.bus.dma[index].transfer = enabled;
            if enabled {
                self.bus.dma[index].table = self.bus.dma[index].a_address;
                self.clock += BYTE_CLOCKS;
                self.load_hdma_entry(index);
            }
        }
        if self.bus.io.hdma_enabled != 0 {
            self.clock += 18;
        }
    }

    pub(crate) fn run_hdma(&mut self) {
        if self.bus.io.hdma_enabled == 0 {
            return;
        }
        let start = self.clock;
        self.clock += 18;
        let enabled = self.bus.io.hdma_enabled;
        for index in (0..8).filter(|&i| enabled >> i & 1 != 0) {
            if !self.bus.dma[index].active {
                continue;
            }
            self.clock += BYTE_CLOCKS;
            if self.bus.dma[index].transfer {
                self.transfer_hdma_unit(index);
            }
            let channel = &mut self.bus.dma[index];
            channel.line_counter = channel.line_counter.wrapping_sub(1);
            channel.transfer = channel.line_counter & 0x80 != 0;
            if channel.line_counter & 0x7F == 0 {
                self.load_hdma_entry(index);
            }
        }
        // A waiting loop does not notice transfers that leave memory alone.
        self.idle.shift_clock(self.clock - start);
        self.idle.dirty |= self.hdma_writes_memory();
    }

    /// Whether an enabled channel writes work RAM or anything else on the A bus.
    pub(crate) fn hdma_writes_memory(&self) -> bool {
        let enabled = self.bus.io.hdma_enabled;
        self.bus.dma.iter().enumerate().any(|(index, channel)| {
            enabled >> index & 1 != 0
                && (channel.reads_b_bus() || matches!(channel.b_address, 0x7D..=0x83))
        })
    }

    fn transfer_hdma_unit(&mut self, index: usize) {
        let channel = self.bus.dma[index].clone();
        for &offset in channel.pattern() {
            let address = if channel.indirect() {
                let at = self.bus.dma[index].count;
                self.bus.dma[index].count = at.wrapping_add(1);
                u32::from(channel.indirect_bank) << 16 | u32::from(at)
            } else {
                self.next_table_address(index)
            };
            let register = channel.b_address.wrapping_add(offset);
            self.transfer(address, register, channel.reads_b_bus());
            self.clock += BYTE_CLOCKS;
        }
    }

    fn next_table_address(&mut self, index: usize) -> u32 {
        let channel = &mut self.bus.dma[index];
        let address = u32::from(channel.a_bank) << 16 | u32::from(channel.table);
        channel.table = channel.table.wrapping_add(1);
        address
    }

    fn read_table_byte(&mut self, index: usize) -> u8 {
        let address = self.next_table_address(index);
        self.read_a_bus(address)
    }

    fn load_hdma_entry(&mut self, index: usize) {
        let counter = self.read_table_byte(index);
        self.bus.dma[index].line_counter = counter;
        self.bus.dma[index].active = counter != 0;
        self.bus.dma[index].transfer = counter != 0;
        if self.bus.dma[index].indirect() && counter != 0 {
            let low = self.read_table_byte(index);
            let high = self.read_table_byte(index);
            self.bus.dma[index].count = u16::from_le_bytes([low, high]);
            self.clock += 2 * BYTE_CLOCKS;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::cartridge::Cartridge;
    use crate::console::Console;

    #[test]
    fn hdma_enabled_inside_the_frame_goes_on_from_the_registers() {
        let rom = include_bytes!("../../../test-assets/roms/nostyra-test.sfc");
        let mut console = Console::new(&Cartridge::parse(rom, |_| None).unwrap());
        console.bus.io.hdma_enabled = 0;
        console.start_hdma();
        console.write_bus(0x7E_2000, 0x05);
        let channel = &mut console.bus.dma[3];
        (channel.control, channel.b_address) = (0, 0x80);
        (channel.a_bank, channel.table, channel.line_counter) = (0x7E, 0x2000, 1);
        console.bus.io.hdma_enabled = 1 << 3;
        console.run_hdma();
        assert_eq!(console.bus.dma[3].line_counter, 5);
        assert_eq!(console.bus.dma[3].table, 0x2001);
    }
}
