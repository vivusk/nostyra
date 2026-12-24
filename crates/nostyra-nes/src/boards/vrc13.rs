//! Konami VRC1 and VRC3.

use nostyra_core_kit::state_fields;

use super::{Board, Timer};
use crate::banks::Banks;

#[derive(Default)]
pub struct Vrc1 {
    prg: [u8; 3],
    chr: [u8; 2],
    /// Mirroring and the highest bits of the CHR banks.
    control: u8,
}

state_fields!(Vrc1: prg, chr, control);

impl Board for Vrc1 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address >> 12 {
            0x8 => self.prg[0] = value & 0xF,
            0x9 => self.control = value,
            0xA => self.prg[1] = value & 0xF,
            0xC => self.prg[2] = value & 0xF,
            0xE => self.chr[0] = value & 0xF,
            0xF => self.chr[1] = value & 0xF,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        for (slot, bank) in self.prg.into_iter().enumerate() {
            banks.prg8(slot, bank.into());
        }
        banks.prg8(3, -1);
        banks.chr4(0, (self.chr[0] | self.control << 3 & 0x10).into());
        banks.chr4(1, (self.chr[1] | self.control << 2 & 0x10).into());
        banks.mirror_horizontally(self.control & 1 != 0);
    }
}

#[derive(Default)]
pub struct Vrc3 {
    prg: u8,
    latch: u16,
    counter: u16,
    /// Bit 0: on after acknowledging, 1: on, 2: only the lower eight bits count.
    control: u8,
    irq: bool,
}

state_fields!(Vrc3: prg, latch, counter, control, irq);

impl Vrc3 {
    fn mask(&self) -> u16 {
        if self.control & 4 != 0 {
            0xFF
        } else {
            0xFFFF
        }
    }
}

impl Board for Vrc3 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address >> 12 {
            digit @ 0x8..=0xB => {
                let shift = (digit - 8) * 4;
                self.latch = self.latch & !(0xF << shift) | u16::from(value & 0xF) << shift;
            }
            0xC => {
                self.irq = false;
                self.control = value & 7;
                if value & 2 != 0 {
                    self.counter = self.latch;
                }
            }
            0xD => {
                self.irq = false;
                self.control = self.control & !2 | self.control << 1 & 2;
            }
            0xF => self.prg = value & 7,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        banks.prg16(0, self.prg.into());
        banks.prg16(1, -1);
    }

    fn timer(&self) -> Timer {
        Timer::Cycles
    }

    fn count(&mut self, mut steps: u32) {
        if self.control & 2 == 0 {
            return;
        }
        let mask = self.mask();
        while steps > 0 {
            let left = u32::from(mask - (self.counter & mask)) + 1;
            if steps < left {
                self.counter = self.counter & !mask | ((self.counter & mask) + steps as u16);
                return;
            }
            steps -= left;
            self.counter = self.counter & !mask | self.latch & mask;
            self.irq = true;
        }
    }

    fn steps_to_irq(&self) -> Option<u32> {
        let mask = self.mask();
        (self.control & 2 != 0 && !self.irq).then(|| u32::from(mask - (self.counter & mask)) + 1)
    }

    fn irq(&self) -> bool {
        self.irq
    }
}
