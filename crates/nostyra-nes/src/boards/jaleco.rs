//! Jaleco SS 88006: every number is written in two halves.

use nostyra_core_kit::state_fields;

use super::{Board, Timer};
use crate::banks::Banks;

#[derive(Default)]
pub struct Ss88006 {
    prg: [u8; 3],
    chr: [u8; 8],
    ram: u8,
    mirroring: u8,
    latch: u16,
    counter: u16,
    control: u8,
    irq: bool,
}

state_fields!(Ss88006: prg, chr, ram, mirroring, latch, counter, control, irq);

impl Ss88006 {
    /// The bits of the counter that count.
    fn mask(&self) -> u16 {
        match self.control {
            control if control & 8 != 0 => 0xF,
            control if control & 4 != 0 => 0xFF,
            control if control & 2 != 0 => 0xFFF,
            _ => 0xFFFF,
        }
    }
}

fn set_half(number: &mut u8, high: bool, value: u8) {
    *number = if high {
        *number & 0xF | value << 4
    } else {
        *number & 0xF0 | value & 0xF
    };
}

impl Board for Ss88006 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        let register = address & 3;
        let high = register & 1 != 0;
        // Two numbers of two halves in each 4 KiB.
        let number = usize::from((address >> 12 & 7) << 1 | register >> 1);
        match address & 0xF003 {
            0x9002 => self.ram = value,
            0x8000..=0x9001 => set_half(&mut self.prg[number], high, value),
            0xA000..=0xD003 => set_half(&mut self.chr[number - 4], high, value),
            0xE000..=0xE003 => {
                let shift = register * 4;
                self.latch = self.latch & !(0xF << shift) | u16::from(value & 0xF) << shift;
            }
            0xF000 => {
                self.irq = false;
                self.counter = self.latch;
            }
            0xF001 => {
                self.irq = false;
                self.control = value & 0xF;
            }
            0xF002 => self.mirroring = value & 3,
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
        match self.ram & 3 {
            3 => banks.ram(0),
            1 => {
                banks.ram(0);
                banks.protect_ram();
            }
            _ => banks.no_ram(),
        }
        match self.mirroring {
            0 => banks.mirror_horizontally(true),
            1 => banks.mirror_horizontally(false),
            page => banks.single_screen(u32::from(page) - 2),
        }
    }

    fn timer(&self) -> Timer {
        Timer::Cycles
    }

    fn count(&mut self, steps: u32) {
        if self.control & 1 != 0 {
            let mask = self.mask();
            let counter = self.counter & mask;
            self.irq |= counter != 0 && steps >= counter.into();
            let left = counter.wrapping_sub(steps as u16) & mask;
            self.counter = self.counter & !mask | left;
        }
    }

    fn steps_to_irq(&self) -> Option<u32> {
        let mask = self.mask();
        let counter = u32::from(self.counter & mask);
        (self.control & 1 != 0 && !self.irq).then(|| match counter {
            0 => u32::from(mask) + 1,
            _ => counter,
        })
    }

    fn irq(&self) -> bool {
        self.irq
    }
}
