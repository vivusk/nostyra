//! MMC3 (TxROM), which counts scanlines by watching the PPU's address lines, and boards that
//! add something to it.

use nostyra_core_kit::state_fields;

use super::{Board, Timer};
use crate::banks::Banks;
use crate::cartridge::Cartridge;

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

pub struct Mmc3 {
    select: u8,
    banks: [u8; 8],
    horizontal: bool,
    counter: Counter,
    /// The game's part of a cartridge with several, or whatever else a board adds.
    outer: u8,
    mapper: u16,
}

state_fields!(Mmc3: select, banks, horizontal, counter, outer);

impl Mmc3 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            select: 0,
            banks: [0, 2, 4, 5, 6, 7, 0, 1],
            horizontal: false,
            counter: Counter::default(),
            outer: 0,
            mapper: cart.mapper,
        }
    }

    /// On the MMC6 this bit switches its RAM.
    pub(super) fn ram_on(&self) -> bool {
        self.select & 0x20 != 0
    }

    /// The part of the PRG ROM that the game can reach: first bank and how many, less one.
    fn prg_part(&self) -> (i32, i32) {
        let outer = i32::from(self.outer);
        match self.mapper {
            37 => match outer & 7 {
                0..=2 => (0, 7),
                3 => (8, 7),
                4..=6 => (0x10, 0xF),
                _ => (0x18, 7),
            },
            44 if outer & 7 >= 6 => (0x60, 0x1F),
            44 => ((outer & 7) << 4, 0xF),
            47 => ((outer & 1) << 4, 0xF),
            // All six or seven bits; the console wraps them around at the ROM's end.
            _ => (0, 0xFF),
        }
    }

    fn chr_page(&self, bank: u32, banks: &Banks) -> u32 {
        let outer = u32::from(self.outer);
        // Some boards have RAM in place of some of the ROM's banks.
        let ram = match self.mapper {
            74 => bank & !1 == 8,
            119 => bank & 0xC0 == 0x40,
            191 => bank & 0x80 != 0,
            192 => bank & !3 == 8,
            194 => bank & !1 == 0,
            _ => false,
        };
        if ram {
            return banks.chr_ram_page(bank);
        }
        banks.chr_page(match self.mapper {
            37 => bank & 0x7F | (outer & 4) << 5,
            44 if outer & 7 >= 6 => bank | 0x300,
            44 => bank & 0x7F | (outer & 7) << 7,
            47 => bank & 0x7F | (outer & 1) << 7,
            118 => bank & 0x7F,
            119 => bank & 0x3F,
            245 => bank & 7,
            _ => bank,
        })
    }

    fn prg(&self, banks: &mut Banks) {
        let (first, last) = self.prg_part();
        let bank = |bank: i32| first | bank & last;
        let [low, high] = [self.banks[6], self.banks[7]].map(i32::from);
        let (at_8000, at_c000) = if self.select & 0x40 != 0 {
            (2, 0)
        } else {
            (0, 2)
        };
        banks.prg8(at_8000, bank(low));
        banks.prg8(1, bank(high));
        if last == 0xFF {
            banks.prg8(at_c000, -2);
            banks.prg8(3, -1);
        } else {
            banks.prg8(at_c000, bank(-2));
            banks.prg8(3, bank(-1));
        }
        if self.mapper == 245 {
            // The CHR has only RAM; one of its lines selects a half of the ROM.
            let half = i32::from(self.banks[0] & 2) << 5;
            banks.prg8(at_8000, half | low & 0x3F);
            banks.prg8(1, half | high & 0x3F);
            banks.prg8(at_c000, half | 0x3E);
            banks.prg8(3, half | 0x3F);
        }
    }
}

impl Board for Mmc3 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address & 0xE001 {
            0x6000 | 0x6001 if matches!(self.mapper, 37 | 47) => self.outer = value,
            0x8000 => self.select = value,
            0x8001 => self.banks[usize::from(self.select & 7)] = value,
            0xA000 => self.horizontal = value & 1 != 0,
            0xA001 if self.mapper == 44 => self.outer = value,
            // Write protection for the RAM: no game needs it, and those with an MMC6 but an old
            // header, which does not tell, would lose their RAM.
            0xA001 => {}
            0xC000.. => self.counter.write(address, value),
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        let [a, b, c, d, e, f, ..] = self.banks.map(u32::from);
        // Two big banks and four small ones; which half has which can be swapped.
        let swap = if self.select & 0x80 != 0 { 4 } else { 0 };
        let small = [a & !1, a | 1, b & !1, b | 1, c, d, e, f];
        for (slot, bank) in small.into_iter().enumerate() {
            banks.set_chr(slot ^ swap, self.chr_page(bank, banks));
        }
        self.prg(banks);
        match self.mapper {
            37 | 47 => banks.no_ram(),
            // The highest line of the CHR banks goes to the nametables instead.
            118 => {
                for table in 0..4 {
                    banks.nametables[table] = small[table ^ swap] >> 7 & 1;
                }
                return;
            }
            _ => {}
        }
        banks.mirror_horizontally(self.horizontal);
    }

    fn timer(&self) -> Timer {
        Timer::Rises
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
}
