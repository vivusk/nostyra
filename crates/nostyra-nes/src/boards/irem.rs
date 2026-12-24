//! Irem G-101 and H3001.

use nostyra_core_kit::state_fields;

use super::{Board, Timer};
use crate::banks::Banks;
use crate::cartridge::Cartridge;

pub struct G101 {
    prg: [u8; 2],
    chr: [u8; 8],
    mode: u8,
    /// One game has a board without mirroring and modes.
    single_screen: bool,
}

state_fields!(G101: prg, chr, mode);

impl G101 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            prg: [0; 2],
            chr: [0; 8],
            mode: 0,
            single_screen: cart.submapper == 1,
        }
    }
}

impl Board for G101 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address & 0xF000 {
            0x8000 => self.prg[0] = value & 0x1F,
            0x9000 => self.mode = value,
            0xA000 => self.prg[1] = value & 0x1F,
            0xB000 => self.chr[usize::from(address & 7)] = value,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        let swap = self.mode & 2 != 0 && !self.single_screen;
        let (at_8000, at_c000) = if swap { (2, 0) } else { (0, 2) };
        banks.prg8(at_8000, self.prg[0].into());
        banks.prg8(1, self.prg[1].into());
        banks.prg8(at_c000, -2);
        banks.prg8(3, -1);
        for (slot, bank) in self.chr.into_iter().enumerate() {
            banks.chr1(slot, bank.into());
        }
        if self.single_screen {
            banks.single_screen(0);
        } else {
            banks.mirror_horizontally(self.mode & 1 != 0);
        }
    }
}

pub struct H3001 {
    prg: [u8; 3],
    chr: [u8; 8],
    horizontal: bool,
    latch: u16,
    counter: u16,
    counting: bool,
    irq: bool,
}

state_fields!(H3001: prg, chr, horizontal, latch, counter, counting, irq);

impl Default for H3001 {
    fn default() -> Self {
        Self {
            prg: [0, 1, 0xFE],
            chr: [0; 8],
            horizontal: false,
            latch: 0,
            counter: 0,
            counting: false,
            irq: false,
        }
    }
}

impl Board for H3001 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        let register = address & 7;
        match (address & 0xF000, register) {
            (0x8000, 0) => self.prg[0] = value,
            (0x9000, 1) => self.horizontal = value & 0x80 != 0,
            (0x9000, 3) => {
                self.counting = value & 0x80 != 0;
                self.irq = false;
            }
            (0x9000, 4) => {
                self.counter = self.latch;
                self.irq = false;
            }
            (0x9000, 5) => self.latch = self.latch & 0xFF | u16::from(value) << 8,
            (0x9000, 6) => self.latch = self.latch & 0xFF00 | u16::from(value),
            (0xA000, 0) => self.prg[1] = value,
            (0xB000, _) => self.chr[usize::from(register)] = value,
            (0xC000, 0) => self.prg[2] = value,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        for (slot, bank) in self.prg.into_iter().enumerate() {
            banks.prg8(slot, bank.into());
        }
        banks.prg8(3, -1);
        for (slot, bank) in self.chr.into_iter().enumerate() {
            banks.chr1(slot, bank.into());
        }
        banks.mirror_horizontally(self.horizontal);
    }

    fn timer(&self) -> Timer {
        Timer::Cycles
    }

    fn count(&mut self, steps: u32) {
        if self.counting && self.counter > 0 {
            self.irq |= steps >= self.counter.into();
            self.counter = self.counter.saturating_sub(steps.min(0xFFFF) as u16);
        }
    }

    fn steps_to_irq(&self) -> Option<u32> {
        (self.counting && self.counter > 0).then(|| self.counter.into())
    }

    fn irq(&self) -> bool {
        self.irq
    }
}
