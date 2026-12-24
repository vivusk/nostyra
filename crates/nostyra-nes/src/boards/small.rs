//! Boards with two or three separate registers and nothing else.

use nostyra_core_kit::state_fields;

use super::Board;
use crate::banks::Banks;
use crate::cartridge::Cartridge;

/// Camerica's UNROM. One game, Fire Hawk, also switches a single nametable.
#[derive(Default)]
pub struct Camerica {
    bank: u8,
    /// 0 as wired, 1 only the first, 2 only the second.
    screen: u8,
}

state_fields!(Camerica: bank, screen);

impl Board for Camerica {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address {
            0x9000..=0x9FFF => self.screen = 1 + (value >> 4 & 1),
            0x8000.. => self.bank = value,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        banks.prg16(0, self.bank.into());
        banks.prg16(1, -1);
        match self.screen {
            0 => banks.mirror_as_wired(),
            screen => banks.single_screen(u32::from(screen) - 1),
        }
    }
}

/// NINA-001: its registers are the last bytes of the RAM.
#[derive(Default)]
pub struct Nina1 {
    prg: u8,
    chr: [u8; 2],
}

state_fields!(Nina1: prg, chr);

impl Board for Nina1 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address {
            0x7FFD => self.prg = value & 1,
            0x7FFE | 0x7FFF => self.chr[usize::from(address & 1)] = value & 0xF,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        banks.watched_ram();
        banks.prg32(self.prg.into());
        banks.chr4(0, self.chr[0].into());
        banks.chr4(1, self.chr[1].into());
    }
}

/// Jaleco JF-17 (72) and JF-19 (92): the upper bits say which bank the lower ones are.
pub struct Jaleco {
    /// The bank at 0xC000 is switched instead of the one at 0x8000.
    upper: bool,
    last: u8,
    prg: u8,
    chr: u8,
}

state_fields!(Jaleco: last, prg, chr);

impl Jaleco {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            upper: cart.mapper == 92,
            last: 0,
            prg: 0,
            chr: 0,
        }
    }
}

impl Board for Jaleco {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        if address < 0x8000 {
            return;
        }
        // A bit that goes up takes the number over.
        let up = value & !self.last;
        self.last = value;
        if up & 0x80 != 0 {
            self.prg = value & 0xF;
        }
        if up & 0x40 != 0 {
            self.chr = value & 0xF;
        }
    }

    fn has_conflicts(&self) -> bool {
        true
    }

    fn banks(&self, banks: &mut Banks) {
        if self.upper {
            banks.prg16(0, 0);
            banks.prg16(1, self.prg.into());
        } else {
            banks.prg16(0, self.prg.into());
            banks.prg16(1, -1);
        }
        banks.chr8(self.chr.into());
    }
}

/// CNROM whose CHR ROM answers only to the right number, against copying.
pub struct Protected {
    /// The number, if the header tells.
    key: Option<u8>,
    value: u8,
}

state_fields!(Protected: value);

impl Protected {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            key: cart.submapper.checked_sub(4),
            value: 1,
        }
    }
}

impl Board for Protected {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        if address >= 0x8000 {
            self.value = value;
        }
    }

    fn banks(&self, banks: &mut Banks) {
        let answers = match self.key {
            Some(key) => self.value & 3 == key,
            None => self.value & 0xF != 0 && self.value != 0x13,
        };
        if answers {
            banks.chr8(0);
        } else {
            banks.no_chr();
        }
    }

    fn has_conflicts(&self) -> bool {
        true
    }
}
