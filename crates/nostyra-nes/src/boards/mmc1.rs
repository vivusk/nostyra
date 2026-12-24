//! MMC1 (SxROM): a register that is filled bit by bit.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use super::Board;
use crate::banks::Banks;
use crate::cartridge::Cartridge;

pub struct Mmc1 {
    registers: Registers,
    /// Mapper 155: the first version of the chip cannot switch its RAM off.
    always_ram: bool,
}

struct Registers {
    /// The bits so far below a 1 that marks how many there are.
    shift: u8,
    control: u8,
    chr: [u8; 2],
    prg: u8,
}

state_fields!(Registers: shift, control, chr, prg);

const EMPTY: u8 = 0x10;

impl Mmc1 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            registers: Registers {
                shift: EMPTY,
                control: 0x0C,
                chr: [0; 2],
                prg: 0,
            },
            always_ram: cart.mapper == 155,
        }
    }
}

impl Board for Mmc1 {
    fn write(&mut self, address: u16, value: u8, again: bool) {
        if address < 0x8000 {
            return;
        }
        let r = &mut self.registers;
        // Of two writes in a row, as read-modify-write instructions make, it takes the first.
        if again {
            return;
        }
        if value & 0x80 != 0 {
            r.shift = EMPTY;
            r.control |= 0x0C;
            return;
        }
        let full = r.shift & 1 != 0;
        r.shift = r.shift >> 1 | (value & 1) << 4;
        if !full {
            return;
        }
        let value = std::mem::replace(&mut r.shift, EMPTY);
        match address >> 13 & 3 {
            0 => r.control = value,
            1 => r.chr[0] = value,
            2 => r.chr[1] = value,
            _ => r.prg = value,
        }
    }

    fn banks(&self, banks: &mut Banks) {
        let r = &self.registers;
        let [first, second] = r.chr.map(u32::from);
        if r.control & 0x10 != 0 {
            banks.chr4(0, first);
            banks.chr4(1, second);
        } else {
            banks.chr8(first >> 1);
        }
        // The CHR lines do more on boards that do not need them for CHR: the highest one
        // selects a half of 512 KiB ROMs, others a bank of RAM.
        let half = if banks.size.prg_rom > 32 {
            i32::from(r.chr[0] & 0x10)
        } else {
            0
        };
        let bank = i32::from(r.prg & 0xF);
        match r.control >> 2 & 3 {
            0 | 1 => banks.prg32((half | bank) >> 1),
            2 => {
                banks.prg16(0, half);
                banks.prg16(1, half | bank);
            }
            _ => {
                banks.prg16(0, half | bank);
                banks.prg16(1, half | 0xF);
            }
        }
        match banks.size.prg_ram {
            // The RAM that the battery keeps is the second chip on these boards, but comes
            // first in ours.
            2 => banks.ram(u32::from(r.chr[0] >> 3 & 1) ^ 1),
            _ => banks.ram(u32::from(r.chr[0] >> 2 & 3)),
        }
        if r.prg & 0x10 != 0 && !self.always_ram {
            banks.no_ram();
        }
        match r.control & 3 {
            side @ (0 | 1) => banks.single_screen(side.into()),
            2 => banks.mirror_horizontally(false),
            _ => banks.mirror_horizontally(true),
        }
    }

    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        self.registers.sync(codec);
        self.registers.shift = self.registers.shift & 0x1F | u8::from(self.registers.shift == 0);
    }
}
