//! CX4 (Mega Man X2 and X3): the registers the SNES sees around the HG51B169 processor.

use super::cx4_cpu::{own_ram, Cpu};
use crate::memory_map::MemoryMap;
use crate::state_codec::{state_fields, StateCodec, StateItem};

const FIRST_REGISTER: u16 = 0x7F40;
const LAST_REGISTER: u16 = 0x7FAF;

/// The control registers $7F40-$7F7F as last written; most only matter as numbers to
/// start something with. Offsets are from $7F40.
struct Control {
    bytes: [u8; 0x40],
    irq: bool,
    /// 29ths of a chip clock left over from converting master clocks.
    remainder: i32,
}

state_fields!(Control: bytes, irq, remainder);

pub struct Cx4 {
    control: Control,
    cpu: Cpu,
}

/// Names for the control bytes, relative to $7F40.
const DMA_SOURCE: usize = 0x00;
const DMA_LENGTH: usize = 0x03;
const DMA_TARGET: usize = 0x05;
const PRELOAD: usize = 0x08;
const PROGRAM_BASE: usize = 0x09;
const PAGE: usize = 0x0D;
const START: usize = 0x0F;
const WAIT: usize = 0x10;
const IRQ_OFF: usize = 0x11;
const STOP: usize = 0x13;
const IRQ_CLEAR: usize = 0x1E;
/// Replacements for the SNES vectors at $FFE0 while the chip has the ROM.
const VECTORS: usize = 0x20;

impl Cx4 {
    pub fn new() -> Box<Self> {
        let mut bytes = [0; 0x40];
        bytes[WAIT] = 0x33;
        Box::new(Self {
            control: Control {
                bytes,
                irq: false,
                remainder: 0,
            },
            cpu: Cpu::new(),
        })
    }

    pub fn sync_state(&mut self, codec: &mut StateCodec<'_>) {
        self.control.sync(codec);
        self.cpu.sync_state(codec);
    }

    /// Runs for a number of master clocks: 20 MHz against 21.477 MHz is close to 27/29.
    pub fn run_for(&mut self, map: &MemoryMap, clocks: i32) {
        let ticks = clocks * 27 + self.control.remainder;
        self.control.remainder = ticks % 29;
        self.cpu.budget += ticks / 29;
        if self.cpu.running {
            self.cpu.run(map);
            if !self.cpu.running && self.control.bytes[IRQ_OFF] & 1 == 0 {
                self.control.irq = true;
            }
        }
        if !self.cpu.running {
            // Idle time cannot be saved up, but a transfer still has to be paid for.
            self.cpu.budget = self.cpu.budget.min(0);
        }
    }

    pub fn pulls_irq(&self) -> bool {
        self.control.irq
    }

    pub fn is_running(&self) -> bool {
        self.cpu.running
    }

    fn busy(&self) -> bool {
        self.cpu.running || self.cpu.budget < 0
    }

    pub fn snes_vector(&self, vector: u16) -> Option<u16> {
        let at = VECTORS + usize::from(vector.checked_sub(0xFFE0)?);
        let bytes = [
            self.control.bytes[at & 0x3F],
            self.control.bytes[(at + 1) & 0x3F],
        ];
        // A program that leaves the replacements empty keeps its interrupts away itself.
        let target = u16::from_le_bytes(bytes);
        (self.busy() && target != 0).then_some(target)
    }

    pub fn read(&self, address: u32) -> Option<u8> {
        if let Some(index) = own_ram(address) {
            return Some(self.cpu.ram[index]);
        }
        Some(match register(address)? {
            // $7F53-$7F5F all show the status.
            0x13..=0x1F => u8::from(self.busy()) << 6 | u8::from(self.control.irq) << 1,
            at @ 0x00..=0x3F => self.control.bytes[at],
            at => {
                let (number, shift) = split(at);
                (self.cpu.registers[number] >> shift) as u8
            }
        })
    }

    pub fn write(&mut self, map: &MemoryMap, address: u32, value: u8) -> bool {
        if let Some(index) = own_ram(address) {
            self.cpu.ram[index] = value;
            return true;
        }
        let Some(at) = register(address) else {
            return false;
        };
        if at >= 0x40 {
            let (number, shift) = split(at);
            let cell = &mut self.cpu.registers[number];
            *cell = *cell & !(0xFF << shift) | u32::from(value) << shift;
            return true;
        }
        self.control.bytes[at] = value;
        match at {
            _ if at == DMA_TARGET + 2 => self.copy(map),
            PRELOAD => {
                self.cpu.program_base = self.long(PROGRAM_BASE);
                self.cpu.load_page(self.word(PAGE) & 0x7FFF, map);
            }
            START if !self.cpu.running => {
                self.cpu.program_base = self.long(PROGRAM_BASE);
                self.cpu.start(self.word(PAGE), value, map);
            }
            WAIT => {
                (self.cpu.ram_wait, self.cpu.rom_wait) = (value & 7, value >> 4 & 7);
            }
            IRQ_OFF if value & 1 != 0 => self.control.irq = false,
            STOP => self.cpu.running = false,
            IRQ_CLEAR => self.control.irq = false,
            _ => {}
        }
        true
    }

    /// The transfer from the cartridge into the chip's RAM.
    fn copy(&mut self, map: &MemoryMap) {
        let (source, target) = (self.long(DMA_SOURCE), self.long(DMA_TARGET));
        let length = u32::from(self.word(DMA_LENGTH));
        for i in 0..length {
            let value = self.cpu.read_bus((source + i) & 0xFF_FFFF, map);
            self.cpu.write_bus((target + i) & 0xFF_FFFF, value);
        }
        self.cpu.budget -= length as i32 * (2 + i32::from(self.cpu.rom_wait));
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.control.bytes[at], self.control.bytes[at + 1]])
    }

    fn long(&self, at: usize) -> u32 {
        u32::from(self.word(at)) | u32::from(self.control.bytes[at + 2]) << 16
    }
}

/// Offset from $7F40 of a register address.
fn register(address: u32) -> Option<usize> {
    let offset = address as u16;
    (address & 0x40_0000 == 0 && (FIRST_REGISTER..=LAST_REGISTER).contains(&offset))
        .then(|| usize::from(offset - FIRST_REGISTER))
}

/// Register number and bit position of a byte at $7F80-$7FAF.
fn split(at: usize) -> (usize, usize) {
    ((at - 0x40) / 3, (at - 0x40) % 3 * 8)
}
