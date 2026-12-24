//! Sunsoft FME-7 and 5B. The latter's sound is in `expansion_audio`.

use nostyra_core_kit::state_fields;

use super::{Board, Timer};
use crate::banks::Banks;

#[derive(Default)]
pub struct Fme7 {
    command: u8,
    chr: [u8; 8],
    /// Banks at 0x6000 (with two bits that choose RAM), 0x8000, 0xA000 and 0xC000.
    prg: [u8; 4],
    mirroring: u8,
    counter: u16,
    counting: bool,
    irq_on: bool,
    irq: bool,
}

state_fields!(Fme7: command, chr, prg, mirroring, counter, counting, irq_on, irq);

impl Board for Fme7 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address & 0xE000 {
            0x8000 => self.command = value & 0xF,
            0xA000 => match self.command {
                command @ 0..=7 => self.chr[usize::from(command)] = value,
                command @ 8..=11 => self.prg[usize::from(command) - 8] = value,
                12 => self.mirroring = value,
                13 => {
                    self.irq = false;
                    self.irq_on = value & 1 != 0;
                    self.counting = value & 0x80 != 0;
                }
                14 => self.counter = self.counter & 0xFF00 | u16::from(value),
                _ => self.counter = self.counter & 0xFF | u16::from(value) << 8,
            },
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        for (slot, bank) in self.chr.into_iter().enumerate() {
            banks.chr1(slot, bank.into());
        }
        let [low, prg @ ..] = self.prg.map(|bank| i32::from(bank & 0x3F));
        match self.prg[0] >> 6 {
            0 | 2 => banks.prg[0] = banks.rom_page(low),
            1 => banks.no_ram(),
            _ => banks.ram(low as u32),
        }
        for (slot, bank) in prg.into_iter().enumerate() {
            banks.prg8(slot, bank);
        }
        banks.prg8(3, -1);
        banks.mirror_by_number(self.mirroring);
    }

    fn timer(&self) -> Timer {
        Timer::Cycles
    }

    fn count(&mut self, steps: u32) {
        if self.counting {
            self.irq |= self.irq_on && steps > u32::from(self.counter);
            self.counter = self.counter.wrapping_sub(steps as u16);
        }
    }

    fn steps_to_irq(&self) -> Option<u32> {
        (self.counting && self.irq_on && !self.irq).then(|| u32::from(self.counter) + 1)
    }

    fn irq(&self) -> bool {
        self.irq
    }
}
