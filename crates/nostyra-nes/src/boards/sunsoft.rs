//! Sunsoft-3 and Sunsoft-4.

use nostyra_core_kit::state_fields;

use super::{Board, Timer};
use crate::banks::Banks;

#[derive(Default)]
pub struct Sunsoft3 {
    prg: u8,
    chr: [u8; 4],
    mirroring: u8,
    counter: u16,
    /// The next write to the counter is its lower half.
    second_write: bool,
    counting: bool,
    irq: bool,
}

state_fields!(Sunsoft3: prg, chr, mirroring, counter, second_write, counting, irq);

impl Board for Sunsoft3 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address & 0xF800 {
            0x8000 => self.irq = false,
            0x8800 | 0x9800 | 0xA800 | 0xB800 => {
                self.chr[usize::from(address >> 12 & 3)] = value;
            }
            0xC800 => {
                self.counter = if self.second_write {
                    self.counter & 0xFF00 | u16::from(value)
                } else {
                    self.counter & 0xFF | u16::from(value) << 8
                };
                self.second_write = !self.second_write;
            }
            0xD800 => {
                self.counting = value & 0x10 != 0;
                self.second_write = false;
            }
            0xE800 => self.mirroring = value,
            0xF800 => self.prg = value & 0xF,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        banks.prg16(0, self.prg.into());
        banks.prg16(1, -1);
        for (slot, bank) in self.chr.into_iter().enumerate() {
            banks.chr2(slot, bank.into());
        }
        banks.mirror_by_number(self.mirroring);
    }

    fn timer(&self) -> Timer {
        Timer::Cycles
    }

    fn count(&mut self, steps: u32) {
        if !self.counting {
            return;
        }
        if steps > u32::from(self.counter) {
            // It stops itself.
            self.counting = false;
            self.irq = true;
            self.counter = 0xFFFF;
        } else {
            self.counter -= steps as u16;
        }
    }

    fn steps_to_irq(&self) -> Option<u32> {
        self.counting.then(|| u32::from(self.counter) + 1)
    }

    fn irq(&self) -> bool {
        self.irq
    }
}

#[derive(Default)]
pub struct Sunsoft4 {
    prg: u8,
    chr: [u8; 4],
    /// Banks of CHR ROM that can take the place of the nametables.
    tables: [u8; 2],
    mirroring: u8,
}

state_fields!(Sunsoft4: prg, chr, tables, mirroring);

impl Board for Sunsoft4 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        let register = usize::from(address >> 12);
        match register {
            0x8..=0xB => self.chr[register - 8] = value,
            0xC | 0xD => self.tables[register - 0xC] = value | 0x80,
            0xE => self.mirroring = value,
            0xF => self.prg = value,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        banks.prg16(0, (self.prg & 0xF).into());
        banks.prg16(1, -1);
        for (slot, bank) in self.chr.into_iter().enumerate() {
            banks.chr2(slot, bank.into());
        }
        banks.mirror_by_number(self.mirroring);
        if self.mirroring & 0x10 != 0 {
            let tables = self.tables.map(|bank| banks.chr_page(bank.into()));
            banks.nametables = banks.nametables.map(|table| tables[table as usize & 1]);
        }
        if self.prg & 0x10 != 0 {
            banks.ram(0);
        } else {
            banks.no_ram();
        }
    }
}
