//! Cartridges with more than ROM on their board that their header hardly tells about. The
//! product number names them.

use super::eeprom::{Kind, Protocol, Wiring};

/// What a cartridge has besides its ROM.
#[derive(Clone, Copy, Default)]
pub struct Board {
    pub eeprom: Option<Kind>,
    /// Two more controller ports on the cartridge.
    pub j_cart: bool,
    /// The game takes battery memory for a sign of a copy.
    pub no_battery: bool,
}

const fn kind(wiring: Wiring, protocol: Protocol, size: u16, page: u16) -> Kind {
    Kind {
        wiring,
        protocol,
        size,
        page,
    }
}

const SEGA: Kind = kind(Wiring::Sega, Protocol::Tiny, 0x80, 4);
const ARTS: Kind = kind(Wiring::Arts, Protocol::Tiny, 0x80, 4);

/// Beginnings of product numbers.
const EEPROMS: [(&[u8], Kind); 23] = [
    (b"MK-1215", SEGA),
    (b"MK-1228", SEGA),
    (b"G-4524", SEGA),
    (b"G-5538", SEGA),
    (b"PR-1993", SEGA),
    (b"00001211", SEGA),
    (b"00004076", SEGA),
    (b"00054503", SEGA),
    (b"T-50176", ARTS),
    (b"T-50396", ARTS),
    (b"T-50446", ARTS),
    (b"T-50516", ARTS),
    (b"T-50606", ARTS),
    (b"T-081326", kind(Wiring::Jam, Protocol::Small, 0x100, 4)),
    (b"T-81033", kind(Wiring::Jam, Protocol::Small, 0x100, 4)),
    (b"T-081276", kind(Wiring::Split, Protocol::Small, 0x100, 8)),
    (b"T-81406", kind(Wiring::Split, Protocol::Small, 0x200, 16)),
    (b"T-081586", kind(Wiring::Split, Protocol::Small, 0x800, 16)),
    (b"T-81476", kind(Wiring::Split, Protocol::Large, 0x2000, 64)),
    (b"T-81576", kind(Wiring::Split, Protocol::Large, 0x2000, 64)),
    (
        b"T-120106",
        kind(Wiring::Codemasters, Protocol::Small, 0x400, 16),
    ),
    (
        b"T-120096",
        kind(Wiring::Codemasters, Protocol::Small, 0x400, 16),
    ),
    (
        b"T-120146",
        kind(Wiring::Codemasters, Protocol::Large, 0x2000, 64),
    ),
];
const J_CARTS: [&[u8]; 2] = [b"T-120066", b"T-120096"];
const NO_BATTERY: &[u8] = b"T-113016";

impl Board {
    pub fn of_cartridge(rom: &[u8]) -> Self {
        let number = rom.get(0x183..0x18E).unwrap_or_default();
        let known = EEPROMS.iter().find(|(start, _)| number.starts_with(start));
        // A header that speaks of a serial chip means the wiring of Sega's own boards.
        let serial = rom.get(0x1B0..0x1B4) == Some(b"RA\xE8\x40");
        Self {
            eeprom: known.map(|&(_, kind)| kind).or(serial.then_some(SEGA)),
            j_cart: J_CARTS.iter().any(|start| number.starts_with(start)),
            no_battery: number.starts_with(NO_BATTERY),
        }
    }
}
