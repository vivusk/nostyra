//! Konami VRC6 and VRC7. Their sound is in `expansion_audio`.

use nostyra_core_kit::state_fields;

use super::vrc_irq::VrcIrq;
use super::{Board, Timer};
use crate::banks::Banks;
use crate::cartridge::Cartridge;

pub struct Vrc6 {
    prg: [u8; 2],
    chr: [u8; 8],
    control: u8,
    irq: VrcIrq,
    /// Mapper 26 has the two register lines the other way round.
    swapped: bool,
}

state_fields!(Vrc6: prg, chr, control, irq);

/// The address with its two lowest lines swapped.
pub fn swap_lines(address: u16) -> u16 {
    address & !3 | address >> 1 & 1 | address << 1 & 2
}

impl Vrc6 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            prg: [0; 2],
            chr: [0; 8],
            control: 0,
            irq: VrcIrq::default(),
            swapped: cart.mapper == 26,
        }
    }
}

impl Board for Vrc6 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        let address = if self.swapped {
            swap_lines(address)
        } else {
            address
        };
        let register = usize::from(address & 3);
        match address & 0xF003 {
            0x8000..=0x8003 => self.prg[0] = value & 0xF,
            0xB003 => self.control = value,
            0xC000..=0xC003 => self.prg[1] = value & 0x1F,
            0xD000..=0xD003 => self.chr[register] = value,
            0xE000..=0xE003 => self.chr[4 + register] = value,
            0xF000 => self.irq.latch = value,
            0xF001 => self.irq.control(value),
            0xF002 => self.irq.acknowledge(),
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        banks.prg16(0, self.prg[0].into());
        banks.prg8(2, self.prg[1].into());
        banks.prg8(3, -1);
        // All games use the simplest of the chip's many ways to arrange the banks.
        for (slot, bank) in self.chr.into_iter().enumerate() {
            banks.chr1(slot, bank.into());
        }
        banks.mirror_by_number(self.control >> 2);
        if self.control & 0x80 != 0 {
            banks.ram(0);
        } else {
            banks.no_ram();
        }
    }

    fn repair(&mut self) {
        self.irq.repair();
    }

    fn timer(&self) -> Timer {
        Timer::Cycles
    }

    fn count(&mut self, steps: u32) {
        self.irq.count(steps);
    }

    fn steps_to_irq(&self) -> Option<u32> {
        self.irq.cycles_to_irq()
    }

    fn irq(&self) -> bool {
        self.irq.irq()
    }
}

#[derive(Default)]
pub struct Vrc7 {
    prg: [u8; 3],
    chr: [u8; 8],
    control: u8,
    irq: VrcIrq,
}

state_fields!(Vrc7: prg, chr, control, irq);

impl Board for Vrc7 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        // One board uses address line 4, the other line 3.
        let second = address & 0x18 != 0;
        match (address & 0xF000, second) {
            (0x8000, false) => self.prg[0] = value & 0x3F,
            (0x8000, true) => self.prg[1] = value & 0x3F,
            (0x9000, false) => self.prg[2] = value & 0x3F,
            (0xA000..=0xD000, _) => {
                let slot = ((address >> 12) - 0xA) * 2 + u16::from(second);
                self.chr[usize::from(slot)] = value;
            }
            (0xE000, false) => self.control = value,
            (0xE000, true) => self.irq.latch = value,
            (0xF000, false) => self.irq.control(value),
            (0xF000, true) => self.irq.acknowledge(),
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
        banks.mirror_by_number(self.control);
        if self.control & 0x80 != 0 {
            banks.ram(0);
        } else {
            banks.no_ram();
        }
    }

    fn repair(&mut self) {
        self.irq.repair();
    }

    fn timer(&self) -> Timer {
        Timer::Cycles
    }

    fn count(&mut self, steps: u32) {
        self.irq.count(steps);
    }

    fn steps_to_irq(&self) -> Option<u32> {
        self.irq.cycles_to_irq()
    }

    fn irq(&self) -> bool {
        self.irq.irq()
    }
}
