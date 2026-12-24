//! Namco 163 (its sound is in `expansion_audio`), and its simpler relatives 175 and 340.

use nostyra_core_kit::state_fields;

use super::{ram_sizes, Board, Timer};
use crate::banks::Banks;
use crate::cartridge::Cartridge;

const COUNTER_END: u16 = 0x7FFF;

pub struct Namco163 {
    chr: [u8; 8],
    nametables: [u8; 4],
    prg: [u8; 3],
    protection: u8,
    /// Bit 15: on.
    counter: u16,
    irq: bool,
    /// Whether there is RAM next to that in the sound chip.
    has_ram: bool,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Namco163,
    Namco175,
    Namco340,
}

state_fields!(Namco163: chr, nametables, prg, protection, counter, irq);

impl Namco163 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            chr: [0; 8],
            nametables: [0xE0, 0xE0, 0xE1, 0xE1],
            prg: [0; 3],
            protection: 0,
            counter: 0,
            irq: false,
            has_ram: ram_sizes(cart).0.max(ram_sizes(cart).1) >= 0x2000,
            kind: match (cart.mapper, cart.submapper) {
                (19, _) => Kind::Namco163,
                (_, 1) => Kind::Namco175,
                // Only this one can have RAM.
                (_, 0) if cart.battery || cart.ram.is_some_and(|ram| ram != (0, 0)) => {
                    Kind::Namco175
                }
                _ => Kind::Namco340,
            },
        }
    }
}

impl Board for Namco163 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        let slot = usize::from(address >> 11 & 7);
        match address & 0xF800 {
            0x5000 | 0x5800 if self.kind != Kind::Namco163 => {}
            0x5000 => {
                self.counter = self.counter & 0xFF00 | u16::from(value);
                self.irq = false;
            }
            0x5800 => {
                self.counter = self.counter & 0xFF | u16::from(value) << 8;
                self.irq = false;
            }
            0x8000..=0xB800 => self.chr[slot] = value,
            0xC000 if self.kind == Kind::Namco175 => self.protection = value,
            0xC000..=0xD800 => self.nametables[slot] = value,
            0xE000..=0xF000 => self.prg[slot - 4] = value,
            0xF800 => self.protection = value,
            _ => {}
        }
    }

    fn read(&mut self, address: u16) -> Option<u8> {
        match address & 0xF800 {
            0x5000 if self.kind == Kind::Namco163 => Some(self.counter as u8),
            0x5800 if self.kind == Kind::Namco163 => Some((self.counter >> 8) as u8),
            _ => None,
        }
    }

    fn banks(&self, banks: &mut Banks) {
        for (slot, bank) in self.prg.into_iter().enumerate() {
            banks.prg8(slot, (bank & 0x3F).into());
        }
        banks.prg8(3, -1);
        if self.kind != Kind::Namco163 {
            for (slot, bank) in self.chr.into_iter().enumerate() {
                banks.chr1(slot, bank.into());
            }
            if self.kind == Kind::Namco340 {
                match self.prg[0] >> 6 {
                    0 => banks.single_screen(0),
                    1 => banks.mirror_horizontally(false),
                    2 => banks.mirror_horizontally(true),
                    _ => banks.single_screen(1),
                }
            }
            return;
        }
        // The highest numbers show the console's nametables, in the pattern memory unless
        // it is forbidden for that half.
        for (slot, bank) in self.chr.into_iter().enumerate() {
            let allowed = self.prg[1] & 0x40 << (slot / 4) == 0;
            let page = if bank >= 0xE0 && allowed {
                (bank & 1).into()
            } else {
                banks.chr_page(bank.into())
            };
            banks.set_chr(slot, page);
        }
        for (table, bank) in self.nametables.into_iter().enumerate() {
            banks.nametables[table] = if bank >= 0xE0 {
                (bank & 1).into()
            } else {
                banks.chr_page(bank.into())
            };
        }
        if !self.has_ram {
            banks.no_ram();
            return;
        }
        banks.ram(0);
        if self.protection & 0xF0 != 0x40 {
            banks.protect_ram();
        }
    }

    fn timer(&self) -> Timer {
        if self.kind == Kind::Namco163 {
            Timer::Cycles
        } else {
            Timer::None
        }
    }

    fn count(&mut self, steps: u32) {
        let left = u32::from(COUNTER_END - (self.counter & COUNTER_END));
        if self.counter & 0x8000 != 0 && left > 0 {
            self.irq |= steps >= left;
            self.counter += steps.min(left) as u16;
        }
    }

    fn steps_to_irq(&self) -> Option<u32> {
        let left = u32::from(COUNTER_END - (self.counter & COUNTER_END));
        (self.counter & 0x8000 != 0 && left > 0).then_some(left)
    }

    fn irq(&self) -> bool {
        self.irq
    }
}
