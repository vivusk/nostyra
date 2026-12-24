//! Namco 108 (DxROM): the MMC3's ancestor, without counter and mirroring, and boards that
//! wire its CHR lines in other ways.

use nostyra_core_kit::state_fields;

use super::Board;
use crate::banks::Banks;
use crate::cartridge::Cartridge;

pub struct Namco108 {
    select: u8,
    banks: [u8; 8],
    screen: u8,
    mapper: u16,
}

state_fields!(Namco108: select, banks, screen);

impl Namco108 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            select: 0,
            banks: [0, 2, 4, 5, 6, 7, 0, 1],
            screen: 0,
            mapper: cart.mapper,
        }
    }
}

impl Board for Namco108 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        if address < 0x8000 {
            return;
        }
        self.screen = value >> 6 & 1;
        match address & 0xE001 {
            0x8000 => self.select = value,
            0x8001 => self.banks[usize::from(self.select & 7)] = value & 0x3F,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        let [a, b, c, d, e, f, first, second] = self.banks.map(u32::from);
        if self.mapper == 76 {
            for (slot, bank) in [c, d, e, f].into_iter().enumerate() {
                banks.chr2(slot, bank);
            }
        } else {
            // The right half of the pattern memory has its own half of the ROM.
            let right = if matches!(self.mapper, 88 | 154) {
                0x40
            } else {
                0
            };
            banks.chr2(0, a >> 1);
            banks.chr2(1, b >> 1);
            for (slot, bank) in [c, d, e, f].into_iter().enumerate() {
                banks.chr1(4 + slot, bank | right);
            }
        }
        banks.prg8(0, first as i32);
        banks.prg8(1, second as i32);
        banks.prg8(2, -2);
        banks.prg8(3, -1);
        match self.mapper {
            95 => {
                let (left, right) = (a >> 5 & 1, b >> 5 & 1);
                banks.nametables = [left, left, right, right];
            }
            154 => banks.single_screen(self.screen.into()),
            _ => {}
        }
    }
}
