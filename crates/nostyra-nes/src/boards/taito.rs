//! Taito TC0190 and TC0690, X1-005 and X1-017.

use nostyra_core_kit::state_fields;

use super::mmc3::Counter;
use super::{Board, Timer};
use crate::banks::Banks;
use crate::cartridge::Cartridge;

pub struct Tc0190 {
    prg: [u8; 2],
    /// Two banks of 2 KiB and four of 1 KiB.
    chr: [u8; 6],
    horizontal: bool,
    counter: Counter,
    /// The later chip: with the MMC3's counter, and mirroring in a register of its own.
    tc0690: bool,
}

state_fields!(Tc0190: prg, chr, horizontal, counter);

impl Tc0190 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            prg: [0; 2],
            chr: [0; 6],
            horizontal: false,
            counter: Counter::default(),
            tc0690: cart.mapper == 48,
        }
    }
}

impl Board for Tc0190 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        let register = usize::from(address & 3);
        match address & 0xE003 {
            0x8000 => {
                self.prg[0] = value & 0x3F;
                if !self.tc0690 {
                    self.horizontal = value & 0x40 != 0;
                }
            }
            0x8001 => self.prg[1] = value & 0x3F,
            0x8002 | 0x8003 => self.chr[register - 2] = value,
            0xA000..=0xA003 => self.chr[2 + register] = value,
            _ if !self.tc0690 => {}
            // The MMC3's registers in another order, and the lines to count upside down.
            0xC000 => self.counter.write(0xC000, !value),
            0xC001 => self.counter.write(0xC001, value),
            0xC002 => self.counter.write(0xE001, value),
            0xC003 => self.counter.write(0xE000, value),
            0xE000 => self.horizontal = value & 0x40 != 0,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        banks.prg8(0, self.prg[0].into());
        banks.prg8(1, self.prg[1].into());
        banks.prg8(2, -2);
        banks.prg8(3, -1);
        two_big_four_small(banks, self.chr, 0);
        banks.mirror_horizontally(self.horizontal);
    }

    fn timer(&self) -> Timer {
        if self.tc0690 {
            Timer::Rises
        } else {
            Timer::None
        }
    }

    fn count(&mut self, steps: u32) {
        self.counter.count(steps);
    }

    fn steps_to_irq(&self) -> Option<u32> {
        self.counter.steps_to_irq()
    }

    fn irq(&self) -> bool {
        self.counter.irq()
    }

    fn irq_delay(&self) -> i32 {
        // Without it a game's picture shakes.
        4
    }
}

/// `swap` 4: the other half of the pattern memory first.
fn two_big_four_small(banks: &mut Banks, chr: [u8; 6], swap: usize) {
    let [a, b, small @ ..] = chr.map(u32::from);
    for (slot, bank) in [a * 2, a * 2 + 1, b * 2, b * 2 + 1].into_iter().enumerate() {
        banks.chr1(slot ^ swap, bank);
    }
    for (slot, bank) in small.into_iter().enumerate() {
        banks.chr1((4 + slot) ^ swap, bank);
    }
}

pub struct X1005 {
    prg: [u8; 3],
    chr: [u8; 6],
    vertical: bool,
    ram_on: bool,
    /// 128 bytes that appear twice; both copies are in the file that Mesen and FCEUmm keep.
    ram: [u8; 256],
    /// Mapper 207: the highest line of the CHR banks selects the nametables.
    wired_tables: bool,
}

state_fields!(X1005: prg, chr, vertical, ram_on);

impl X1005 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            prg: [0; 3],
            chr: [0; 6],
            vertical: false,
            ram_on: false,
            ram: [0; 256],
            wired_tables: cart.mapper == 207,
        }
    }
}

impl Board for X1005 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        let register = usize::from(address & 0xF);
        match address {
            0x7EF0..=0x7EF5 => self.chr[register] = value,
            0x7EF6 | 0x7EF7 => self.vertical = value & 1 != 0,
            0x7EF8 | 0x7EF9 => self.ram_on = value == 0xA3,
            0x7EFA..=0x7EFF => self.prg[(register - 0xA) / 2] = value,
            0x7F00..=0x7FFF if self.ram_on => {
                let at = usize::from(address & 0x7F);
                (self.ram[at], self.ram[at + 0x80]) = (value, value);
            }
            _ => {}
        }
    }

    fn read(&mut self, address: u16) -> Option<u8> {
        (self.ram_on && address & 0xFF00 == 0x7F00).then(|| self.ram[usize::from(address & 0x7F)])
    }

    fn chip_ram(&mut self) -> Option<&mut [u8]> {
        Some(&mut self.ram)
    }

    fn banks(&self, banks: &mut Banks) {
        banks.no_ram();
        for (slot, bank) in self.prg.into_iter().enumerate() {
            banks.prg8(slot, bank.into());
        }
        banks.prg8(3, -1);
        let mut chr = self.chr;
        if self.wired_tables {
            let [left, right] = [chr[0], chr[1]].map(|bank| u32::from(bank >> 7));
            banks.nametables = [left, left, right, right];
            chr[0] &= 0x7F;
            chr[1] &= 0x7F;
        } else {
            banks.mirror_horizontally(!self.vertical);
        }
        // The two big banks count in steps of 1 KiB here.
        chr[0] >>= 1;
        chr[1] >>= 1;
        two_big_four_small(banks, chr, 0);
    }
}

pub struct X1017 {
    prg: [u8; 3],
    chr: [u8; 6],
    mode: u8,
    /// What was last written to the lock of each part of the RAM.
    keys: [u8; 3],
    /// From 0x6000 on: two parts of 2 KiB and one of 1 KiB.
    ram: [u8; 0x1400],
}

state_fields!(X1017: prg, chr, mode, keys);

impl Default for X1017 {
    fn default() -> Self {
        Self {
            prg: [0; 3],
            chr: [0; 6],
            mode: 0,
            keys: [0; 3],
            ram: [0; 0x1400],
        }
    }
}

impl X1017 {
    /// The RAM at an address, if its part has the right key.
    fn unlocked(&mut self, address: u16) -> Option<&mut u8> {
        const KEYS: [u8; 3] = [0xCA, 0x69, 0x84];
        let at = usize::from(address.checked_sub(0x6000)?);
        let part = at / 0x800;
        let byte = self.ram.get_mut(at)?;
        (self.keys[part] == KEYS[part]).then_some(byte)
    }
}

impl Board for X1017 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        let register = usize::from(address & 0xF);
        match address {
            0x7EF0..=0x7EF5 => self.chr[register] = value,
            0x7EF6 => self.mode = value,
            0x7EF7..=0x7EF9 => self.keys[register - 7] = value,
            0x7EFA..=0x7EFC => self.prg[register - 0xA] = value,
            _ => {
                if let Some(byte) = self.unlocked(address) {
                    *byte = value;
                }
            }
        }
    }

    fn read(&mut self, address: u16) -> Option<u8> {
        // Locked RAM reads as 0.
        (0x6000..0x7400)
            .contains(&address)
            .then(|| self.unlocked(address).map_or(0, |byte| *byte))
    }

    fn chip_ram(&mut self) -> Option<&mut [u8]> {
        Some(&mut self.ram)
    }

    fn banks(&self, banks: &mut Banks) {
        banks.no_ram();
        for (slot, bank) in self.prg.into_iter().enumerate() {
            banks.prg8(slot, (bank >> 2).into());
        }
        banks.prg8(3, -1);
        let mut chr = self.chr;
        chr[0] >>= 1;
        chr[1] >>= 1;
        two_big_four_small(banks, chr, if self.mode & 2 != 0 { 4 } else { 0 });
        banks.mirror_horizontally(self.mode & 1 == 0);
    }
}
