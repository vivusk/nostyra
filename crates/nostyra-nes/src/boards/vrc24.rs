//! Konami VRC2 and VRC4. The boards connect the chip's two register lines to different
//! address lines.

use nostyra_core_kit::state_fields;

use super::vrc_irq::VrcIrq;
use super::{Board, Timer};
use crate::banks::Banks;
use crate::cartridge::Cartridge;

pub struct Vrc24 {
    prg: [u8; 2],
    chr: [u16; 8],
    mirroring: u8,
    swap: bool,
    irq: VrcIrq,
    /// A single bit in place of RAM.
    bit: u8,
    /// Address lines that count as the chip's lines 0 and 1.
    lines: [u16; 2],
    vrc4: bool,
    /// On boards that may have either chip: address lines that only the VRC2 is on.
    not_swap: u16,
    /// The lowest CHR line is not connected.
    big_chr_banks: bool,
}

state_fields!(Vrc24: prg, chr, mirroring, swap, irq, bit);

impl Vrc24 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        // Old headers do not tell which of two boards it is; no game minds being on both.
        let lines = match (cart.mapper, cart.submapper) {
            (21, 1) => [0x02, 0x04],
            (21, 2) => [0x40, 0x80],
            (21, _) => [0x42, 0x84],
            (22, _) => [0x02, 0x01],
            (23, 1 | 3) => [0x01, 0x02],
            (23, 2) => [0x04, 0x08],
            (23, _) => [0x05, 0x0A],
            (_, 1 | 3) => [0x02, 0x01],
            (_, 2) => [0x08, 0x04],
            _ => [0x0A, 0x05],
        };
        Self {
            prg: [0, 1],
            chr: [0; 8],
            mirroring: 0,
            swap: false,
            irq: VrcIrq::default(),
            bit: 0,
            lines,
            vrc4: cart.mapper != 22 && cart.submapper != 3,
            not_swap: if cart.mapper == 23 && cart.submapper == 0 {
                3
            } else {
                0
            },
            big_chr_banks: cart.mapper == 22,
        }
    }
}

impl Board for Vrc24 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        let line = |mask: u16| u16::from(address & mask != 0);
        let register = line(self.lines[0]) | line(self.lines[1]) << 1;
        match (address & 0xF000, register) {
            (0x6000, _) => self.bit = value & 1,
            (0x8000, _) => self.prg[0] = value & 0x1F,
            (0x9000, 2 | 3) if self.vrc4 && address & self.not_swap == 0 => {
                self.swap = value & 2 != 0
            }
            (0x9000, _) => self.mirroring = value & if self.vrc4 { 3 } else { 1 },
            (0xA000, _) => self.prg[1] = value & 0x1F,
            (0xB000..=0xE000, _) => {
                let slot = ((address >> 12) - 0xB) * 2 + (register >> 1);
                let bank = &mut self.chr[usize::from(slot)];
                let value = u16::from(value);
                *bank = if register & 1 == 0 {
                    *bank & 0x1F0 | value & 0xF
                } else {
                    *bank & 0xF | (value & 0x1F) << 4
                };
            }
            (0xF000, _) if !self.vrc4 => {}
            (0xF000, 0) => self.irq.latch = self.irq.latch & 0xF0 | value & 0xF,
            (0xF000, 1) => self.irq.latch = self.irq.latch & 0xF | value << 4,
            (0xF000, 2) => self.irq.control(value),
            (0xF000, _) => self.irq.acknowledge(),
            _ => {}
        }
    }

    fn read(&mut self, address: u16) -> Option<u8> {
        (address & 0xF000 == 0x6000).then_some(0x60 | self.bit)
    }

    fn banks(&self, banks: &mut Banks) {
        let [first, second] = self.prg.map(i32::from);
        let (at_8000, at_c000) = if self.swap { (2, 0) } else { (0, 2) };
        banks.prg8(at_8000, first);
        banks.prg8(1, second);
        banks.prg8(at_c000, -2);
        banks.prg8(3, -1);
        for (slot, bank) in self.chr.into_iter().enumerate() {
            banks.chr1(slot, u32::from(bank) >> u32::from(self.big_chr_banks));
        }
        banks.mirror_by_number(self.mirroring);
    }

    fn repair(&mut self) {
        self.irq.repair();
    }

    fn timer(&self) -> Timer {
        if self.vrc4 {
            Timer::Cycles
        } else {
            Timer::None
        }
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
