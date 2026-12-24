//! Many games in one cartridge: the menu writes to an address whose bits are bank numbers.

use nostyra_core_kit::state_fields;

use super::latches::Written;
use super::Board;
use crate::banks::Banks;

type Latch = (fn(u16) -> bool, fn(Written, &mut Banks));

/// Two equal banks of 16 KiB, or one of 32.
fn one_or_two(banks: &mut Banks, bank: u16, two_equal: bool) {
    let bank = i32::from(bank);
    if two_equal {
        banks.prg16(0, bank);
        banks.prg16(1, bank);
    } else {
        banks.prg32(bank >> 1);
    }
}

/// Those with nothing but this address (and value) to keep.
pub(super) fn latch(mapper: u16) -> Option<Latch> {
    let rom: fn(u16) -> bool = |address| address >= 0x8000;
    let show: fn(Written, &mut Banks) = match mapper {
        58 => |w, banks| {
            one_or_two(banks, w.address & 7, w.address & 0x40 != 0);
            banks.chr8((w.address >> 3 & 7).into());
            banks.mirror_horizontally(w.address & 0x80 != 0);
        },
        200 => |w, banks| {
            one_or_two(banks, w.address & 7, true);
            banks.chr8((w.address & 7).into());
            banks.mirror_horizontally(w.address & 8 != 0);
        },
        202 => |w, banks| {
            let bank = w.address >> 1 & 7;
            banks.prg16(0, bank.into());
            banks.prg16(1, (bank + u16::from(w.address & 9 == 9)).into());
            banks.chr8((w.address >> 1 & 7).into());
            banks.mirror_horizontally(w.address & 1 != 0);
        },
        203 => |w, banks| {
            one_or_two(banks, u16::from(w.value) >> 2, true);
            banks.chr8((w.value & 3).into());
        },
        225 | 255 => |w, banks| {
            let high = w.address >> 8 & 0x40;
            one_or_two(banks, high | w.address >> 6 & 0x3F, w.address & 0x1000 != 0);
            banks.chr8((high | w.address & 0x3F).into());
            banks.mirror_horizontally(w.address & 0x2000 != 0);
        },
        227 => |w, banks| {
            let bank = w.address >> 2 & 0x1F | w.address >> 3 & 0x20;
            match (w.address & 0x80 != 0, w.address & 0x200 != 0) {
                (true, _) => one_or_two(banks, bank, w.address & 1 == 0),
                (false, last) => {
                    let first = if w.address & 1 != 0 { bank & !1 } else { bank };
                    banks.prg16(0, first.into());
                    banks.prg16(1, if last { bank | 7 } else { bank & !7 }.into());
                }
            }
            banks.mirror_horizontally(w.address & 2 != 0);
        },
        _ => return None,
    };
    Some((rom, show))
}

/// Camerica's Quattro cartridges: four games of four banks.
#[derive(Default)]
pub struct Quattro {
    game: u8,
    bank: u8,
}

state_fields!(Quattro: game, bank);

impl Board for Quattro {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address {
            0x8000..=0xBFFF => self.game = value >> 3 & 3,
            0xC000.. => self.bank = value & 3,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        let game = i32::from(self.game) << 2;
        banks.prg16(0, game | i32::from(self.bank));
        banks.prg16(1, game | 3);
    }
}

/// 76 in 1 and its like: two registers.
#[derive(Default)]
pub struct Bmc226 {
    registers: [u8; 2],
}

state_fields!(Bmc226: registers);

impl Board for Bmc226 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        if address >= 0x8000 {
            self.registers[usize::from(address & 1)] = value;
        }
    }

    fn banks(&self, banks: &mut Banks) {
        let [low, high] = self.registers.map(u16::from);
        let bank = low & 0x1F | low >> 2 & 0x20 | high << 6 & 0x40;
        one_or_two(banks, bank, low & 0x20 != 0);
        banks.mirror_horizontally(low & 0x40 == 0);
    }
}
