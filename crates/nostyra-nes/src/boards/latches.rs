//! Boards that are one or two plain registers: a write to ROM addresses keeps the value
//! (some also the address), and its bits are bank numbers.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use super::Board;
use crate::banks::Banks;
use crate::cartridge::Cartridge;

#[derive(Clone, Copy, Default)]
struct Written {
    value: u8,
    address: u16,
}

state_fields!(Written: value, address);

struct Latch {
    last: Written,
    /// Which addresses reach the register.
    listens: fn(u16) -> bool,
    show: fn(Written, &mut Banks),
    /// ROM and CPU drive the bus together, so the register gets the bits that both have.
    conflicts: bool,
}

impl Board for Latch {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        if (self.listens)(address) {
            self.last = Written { value, address };
        }
    }

    fn banks(&self, banks: &mut Banks) {
        (self.show)(self.last, banks);
    }

    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        self.last.sync(codec);
    }

    fn has_conflicts(&self) -> bool {
        self.conflicts
    }
}

fn rom(address: u16) -> bool {
    address >= 0x8000
}

pub fn board(cart: &Cartridge<'_>) -> Option<Box<dyn Board>> {
    let listens: fn(u16) -> bool = rom;
    let show: fn(Written, &mut Banks) = match cart.mapper {
        // NROM
        0 => |_, _| {},
        // UxROM
        2 => |w, banks| {
            banks.prg16(0, w.value.into());
            banks.prg16(1, -1);
        },
        // CNROM
        3 => |w, banks| banks.chr8(w.value.into()),
        // AxROM
        7 => |w, banks| {
            banks.prg32((w.value & 0xF).into());
            banks.single_screen((w.value >> 4 & 1).into());
        },
        _ => return None,
    };
    Some(Box::new(Latch {
        last: Written::default(),
        listens,
        show,
        conflicts: matches!((cart.mapper, cart.submapper), (2 | 3 | 7, 2)),
    }))
}
