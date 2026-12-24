//! MMC3 (TxROM), which counts scanlines by watching the PPU's address lines.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use super::{Board, Timer};
use crate::banks::Banks;
use crate::cartridge::Cartridge;

pub struct Mmc3 {
    registers: Registers,
}

/// The scanline counter.
#[derive(Default)]
pub struct Counter {
    latch: u8,
    counter: u8,
    reload: bool,
    on: bool,
    irq: bool,
}

state_fields!(Counter: latch, counter, reload, on, irq);

impl Counter {
    /// Writes to 0xC000 to 0xFFFF.
    pub fn write(&mut self, address: u16, value: u8) {
        match address & 0xE001 {
            0xC000 => self.latch = value,
            0xC001 => {
                self.counter = 0;
                self.reload = true;
            }
            0xE000 => (self.on, self.irq) = (false, false),
            _ => self.on = true,
        }
    }

    pub fn count(&mut self, steps: u32) {
        for _ in 0..steps {
            if self.counter == 0 || self.reload {
                self.counter = self.latch;
                self.reload = false;
            } else {
                self.counter -= 1;
            }
            self.irq |= self.counter == 0 && self.on;
        }
    }

    pub fn steps_to_irq(&self) -> Option<u32> {
        if !self.on || self.irq {
            return None;
        }
        Some(if self.counter == 0 || self.reload {
            u32::from(self.latch) + 1
        } else {
            self.counter.into()
        })
    }

    pub fn irq(&self) -> bool {
        self.irq
    }
}

struct Registers {
    select: u8,
    banks: [u8; 8],
    horizontal: bool,
    counter: Counter,
}

state_fields!(Registers: select, banks, horizontal, counter);

impl Mmc3 {
    pub fn new(_cart: &Cartridge<'_>) -> Self {
        Self {
            registers: Registers {
                select: 0,
                banks: [0, 2, 4, 5, 6, 7, 0, 1],
                horizontal: false,
                counter: Counter::default(),
            },
        }
    }
}

impl Board for Mmc3 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        let r = &mut self.registers;
        match address & 0xE001 {
            0x8000 => r.select = value,
            0x8001 => r.banks[usize::from(r.select & 7)] = value,
            0xA000 => r.horizontal = value & 1 != 0,
            // Write protection for the RAM: no game needs it, some with an MMC6 in the same
            // mapper number would lose their RAM.
            0xA001 => {}
            0xC000.. => r.counter.write(address, value),
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        let r = &self.registers;
        let [a, b, c, d, e, f, first, second] = r.banks.map(u32::from);
        // Two big banks and four small ones; which half has which can be swapped.
        let swap = if r.select & 0x80 != 0 { 4 } else { 0 };
        for (slot, bank) in [a & !1, a | 1, b & !1, b | 1, c, d, e, f]
            .into_iter()
            .enumerate()
        {
            banks.chr1(slot ^ swap, bank);
        }
        let (at_8000, at_c000) = if r.select & 0x40 != 0 { (2, 0) } else { (0, 2) };
        banks.prg8(at_8000, first as i32);
        banks.prg8(1, second as i32);
        banks.prg8(at_c000, -2);
        banks.prg8(3, -1);
        banks.mirror_horizontally(r.horizontal);
    }

    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        self.registers.sync(codec);
    }

    fn timer(&self) -> Timer {
        Timer::Rises
    }

    fn count(&mut self, steps: u32) {
        self.registers.counter.count(steps);
    }

    fn steps_to_irq(&self) -> Option<u32> {
        self.registers.counter.steps_to_irq()
    }

    fn irq(&self) -> bool {
        self.registers.counter.irq()
    }
}
