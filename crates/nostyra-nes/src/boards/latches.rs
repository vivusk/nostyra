//! Boards that are one or two plain registers: a write keeps the value (some also the
//! address), and its bits are bank numbers.

use nostyra_core_kit::state_fields;

use super::Board;
use crate::banks::Banks;
use crate::cartridge::{Cartridge, Mirroring};

#[derive(Clone, Copy, Default)]
pub(super) struct Written {
    pub value: u8,
    pub address: u16,
}

state_fields!(Written: value, address);

type Listens = fn(u16) -> bool;
type Show = fn(Written, &mut Banks);

struct Latch {
    last: Written,
    /// Which addresses reach the register.
    listens: Listens,
    show: Show,
    /// ROM and CPU drive the bus together, so the register gets the bits that both have.
    conflicts: bool,
}

state_fields!(Latch: last);

impl Board for Latch {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        if (self.listens)(address) {
            self.last = Written { value, address };
        }
    }

    fn banks(&self, banks: &mut Banks) {
        (self.show)(self.last, banks);
    }

    fn has_conflicts(&self) -> bool {
        self.conflicts
    }
}

fn rom(address: u16) -> bool {
    address >= 0x8000
}

fn ram(address: u16) -> bool {
    (0x6000..0x8000).contains(&address)
}

/// Registers of boards by AVE and Sachen below the RAM.
fn low(address: u16) -> bool {
    address & 0xE100 == 0x4100
}

/// A bank of 16 KiB, with the last one behind it.
fn first_and_last(banks: &mut Banks, bank: u8) {
    banks.prg16(0, bank.into());
    banks.prg16(1, -1);
}

pub fn board(cart: &Cartridge<'_>) -> Option<Box<dyn Board>> {
    let (listens, show) = simple(cart).or_else(|| super::multicarts::latch(cart.mapper))?;
    Some(Box::new(Latch {
        last: Written::default(),
        listens,
        show,
        conflicts: match cart.mapper {
            2 | 3 | 7 | 34 => cart.submapper == 2,
            11 | 78 | 144 => true,
            _ => false,
        },
    }))
}

fn simple(cart: &Cartridge<'_>) -> Option<(Listens, Show)> {
    Some(match cart.mapper {
        // NROM
        0 => (rom, |_, _| {}),
        // UxROM
        2 => (rom, |w, banks| first_and_last(banks, w.value)),
        // CNROM
        3 => (rom, |w, banks| banks.chr8(w.value.into())),
        // AxROM
        7 => (rom, |w, banks| {
            banks.prg32((w.value & 0xF).into());
            banks.single_screen((w.value >> 4 & 1).into());
        }),
        // Color Dreams
        11 | 144 => (rom, |w, banks| {
            banks.prg32((w.value & 3).into());
            banks.chr8((w.value >> 4).into());
        }),
        // CPROM
        13 => (rom, |w, banks| {
            banks.chr4(0, 0);
            banks.chr4(1, (w.value & 3).into());
        }),
        // BNROM
        34 => (rom, |w, banks| banks.prg32(w.value.into())),
        // Bit Corp.
        38 => (
            |address| address & 0xF000 == 0x7000,
            |w, banks| {
                banks.prg32((w.value & 3).into());
                banks.chr8((w.value >> 2 & 3).into());
            },
        ),
        // GxROM
        66 => (rom, |w, banks| {
            banks.prg32((w.value >> 4 & 3).into());
            banks.chr8((w.value & 3).into());
        }),
        // Bandai
        70 => (rom, |w, banks| {
            first_and_last(banks, w.value >> 4);
            banks.chr8((w.value & 0xF).into());
        }),
        152 => (rom, |w, banks| {
            first_and_last(banks, w.value >> 4 & 7);
            banks.chr8((w.value & 0xF).into());
            banks.single_screen((w.value >> 7).into());
        }),
        // Jaleco and Irem boards with the same number and other mirroring
        78 if cart.submapper == 3
            || cart.submapper == 0 && cart.mirroring == Mirroring::FourScreen =>
        {
            (rom, |w, banks| {
                holy_diver(w, banks);
                banks.nametables = if w.value & 8 != 0 {
                    [0, 1, 0, 1]
                } else {
                    [0, 0, 1, 1]
                };
            })
        }
        78 => (rom, |w, banks| {
            holy_diver(w, banks);
            banks.single_screen((w.value >> 3 & 1).into());
        }),
        // NINA-03 and NINA-06
        79 | 146 => (low, |w, banks| {
            banks.prg32((w.value >> 3 & 1).into());
            banks.chr8((w.value & 7).into());
        }),
        113 => (low, |w, banks| {
            banks.prg32((w.value >> 3 & 7).into());
            banks.chr8((w.value & 7 | w.value >> 3 & 8).into());
            banks.mirror_horizontally(w.value & 0x80 == 0);
        }),
        // Jaleco
        86 => (
            |address| address & 0xF000 == 0x6000,
            |w, banks| {
                banks.prg32((w.value >> 4 & 3).into());
                banks.chr8((w.value & 3 | w.value >> 4 & 4).into());
            },
        ),
        87 => (ram, |w, banks| {
            banks.chr8((w.value >> 1 & 1 | w.value << 1 & 2).into());
        }),
        101 => (ram, |w, banks| banks.chr8(w.value.into())),
        140 => (ram, |w, banks| {
            banks.prg32((w.value >> 4 & 3).into());
            banks.chr8((w.value & 0xF).into());
        }),
        // Sunsoft
        89 => (rom, |w, banks| {
            first_and_last(banks, w.value >> 4 & 7);
            banks.chr8((w.value & 7 | w.value >> 4 & 8).into());
            banks.single_screen((w.value >> 3 & 1).into());
        }),
        93 => (rom, |w, banks| first_and_last(banks, w.value >> 4 & 7)),
        184 => (ram, |w, banks| {
            banks.chr4(0, (w.value & 7).into());
            banks.chr4(1, (w.value >> 4 & 7).into());
        }),
        // Capcom
        94 => (rom, |w, banks| first_and_last(banks, w.value >> 2 & 7)),
        // Irem TAM-S1
        97 => (rom, |w, banks| {
            banks.prg16(0, -1);
            banks.prg16(1, (w.value & 0xF).into());
            match w.value >> 6 {
                1 => banks.mirror_horizontally(true),
                2 => banks.mirror_horizontally(false),
                side => banks.single_screen(u32::from(side) & 1),
            }
        }),
        // UNROM with the fixed bank first
        180 => (rom, |w, banks| {
            banks.prg16(0, 0);
            banks.prg16(1, w.value.into());
        }),
        240 => (
            |address| (0x4020..0x6000).contains(&address),
            |w, banks| {
                banks.prg32((w.value >> 4).into());
                banks.chr8((w.value & 0xF).into());
            },
        ),
        241 => (rom, |w, banks| banks.prg32(w.value.into())),
        _ => return None,
    })
}

fn holy_diver(w: Written, banks: &mut Banks) {
    first_and_last(banks, w.value & 7);
    banks.chr8((w.value >> 4).into());
}
