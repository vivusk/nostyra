//! MMC2 (PxROM) and MMC4 (FxROM): fetching certain tiles switches the pattern bank.

use nostyra_core_kit::state_fields;

use super::Board;
use crate::banks::Banks;
use crate::cartridge::Cartridge;
use crate::ppu_tile_source::Source;

pub struct Mmc2 {
    prg: u8,
    /// Banks of 4 KiB for the left half after tile 0xFD and 0xFE, then for the right one.
    chr: [u8; 4],
    horizontal: bool,
    mmc4: bool,
}

state_fields!(Mmc2: prg, chr, horizontal);

impl Mmc2 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            prg: 0,
            chr: [0; 4],
            horizontal: false,
            mmc4: cart.mapper == 10,
        }
    }
}

impl Board for Mmc2 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address >> 12 {
            0xA => self.prg = value & 0xF,
            register @ 0xB..=0xE => self.chr[usize::from(register) - 0xB] = value & 0x1F,
            0xF => self.horizontal = value & 1 != 0,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        if self.mmc4 {
            banks.prg16(0, self.prg.into());
            banks.prg16(1, -1);
        } else {
            banks.prg32(-1);
            banks.prg8(0, self.prg.into());
        }
        let [a, b, c, d] = self.chr.map(|bank| banks.chr_page(u32::from(bank) * 4));
        banks.source = Source::Latched {
            pages: [[a, b], [c, d]],
            first_line_only: !self.mmc4,
        };
        banks.mirror_horizontally(self.horizontal);
    }
}
