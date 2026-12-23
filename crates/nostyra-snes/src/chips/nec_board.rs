//! Boards whose NEC processor runs its original program: DSP-4 and ST011. The program is
//! not part of the emulator; the user supplies it as a firmware file.

use super::upd77::{Model, Upd77};
use crate::cartridge::{Cartridge, ChipKind};
use crate::memory_map::{DspPort, MemoryMap, CHIP_RAM_AT, PAGE, SRAM_AT};
use crate::state_codec::{StateCodec, StateItem};

/// Chip clocks per 1024 master clocks: 7.6 MHz and 15 MHz.
const DSP_SPEED: i32 = 362;
const ST011_SPEED: i32 = 715;
const DSP_RAM: usize = 512;

pub struct NecBoard {
    processor: Upd77,
    speed: i32,
    /// Fraction of a chip clock left over from the last run.
    spare: i32,
    /// Where the chip's RAM is in the memory block, and its size.
    ram_at: usize,
    ram_size: usize,
}

impl NecBoard {
    pub fn new(cart: &Cartridge) -> Box<Self> {
        let (model, speed, ram_at, ram_size) = match cart.chip {
            ChipKind::St011 => (Model::Upd96050, ST011_SPEED, SRAM_AT, PAGE),
            _ => (Model::Upd77c25, DSP_SPEED, CHIP_RAM_AT, DSP_RAM),
        };
        Box::new(Self {
            processor: Upd77::new(model, &cart.firmware),
            speed,
            spare: 0,
            ram_at,
            ram_size,
        })
    }

    pub fn reset(&mut self) {
        self.processor.reset();
    }

    pub fn run_for(&mut self, map: &mut MemoryMap, master_clocks: i32) {
        let units = master_clocks * self.speed + self.spare;
        self.spare = units & 1023;
        let ram = &mut map.data[self.ram_at..self.ram_at + self.ram_size];
        self.processor.run_for(ram, units >> 10);
    }

    /// The ST011 has its two registers next to each other in banks $60-$67.
    pub fn port(&self, map: &MemoryMap, address: u32) -> Option<DspPort> {
        if self.ram_at != SRAM_AT {
            return map.dsp_port(address);
        }
        (address & 0x78_F000 == 0x60_0000).then_some(if address & 1 == 0 {
            DspPort::Data
        } else {
            DspPort::Status
        })
    }

    pub fn read(&mut self, port: DspPort) -> u8 {
        match port {
            DspPort::Data => self.processor.read_data(),
            DspPort::Status => self.processor.read_status(),
        }
    }

    pub fn write(&mut self, port: DspPort, value: u8) {
        if port == DspPort::Data {
            self.processor.write_data(value);
        }
    }

    pub fn sync_state(&mut self, map: &mut MemoryMap, codec: &mut StateCodec<'_>) {
        self.spare.sync(codec);
        self.spare &= 1023;
        self.processor.sync_state(codec);
        if self.ram_at == CHIP_RAM_AT {
            codec.bytes(&mut map.data[CHIP_RAM_AT..CHIP_RAM_AT + DSP_RAM]);
        }
    }
}

/// The ST011's battery RAM in banks $68-$6F, and its registers.
pub fn map_st011_pages(map: &mut MemoryMap) {
    for mirror in [0, 0x80] {
        for bank in 0x60..0x68 {
            map.unmap_page((bank | mirror) << 4);
        }
        for bank in 0x68..0x70 {
            map.map_ram_page((bank | mirror) << 4, SRAM_AT, 8, true);
        }
    }
}
