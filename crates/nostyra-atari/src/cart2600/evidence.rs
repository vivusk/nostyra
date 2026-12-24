//! Counts what a program does that only makes sense on a certain cartridge, against how often
//! the same bytes come up in data by chance.

/// Instructions that read or write a whole address, and the same with an index added to it.
/// Jumps do not count: programs may well go on right next to the addresses that switch.
pub const ABSOLUTE: &[u8] = &[
    0x0C, 0x0D, 0x2C, 0x2D, 0x4D, 0x6D, 0x8C, 0x8D, 0x8E, 0xAC, 0xAD, 0xAE, 0xCC, 0xCD, 0xCE, 0xEC,
    0xED, 0xEE,
];
pub const INDEXED: &[u8] = &[
    0x1D, 0x19, 0x3D, 0x39, 0x5D, 0x59, 0x99, 0x9D, 0xB9, 0xBC, 0xBD, 0xBE, 0xD9, 0xDD, 0x1C, 0x3C,
];
pub const STORES: &[u8] = &[0x8C, 0x8D, 0x8E, 0x99, 0x9D];

/// Addresses that look the same on the console's 13 address lines.
const MIRRORS: f64 = 8.0;

#[derive(Clone, Copy, Debug)]
pub struct Evidence {
    pub found: usize,
    /// How many random bytes of the file's size would have.
    pub expected: f64,
}

impl Evidence {
    /// `odds` is the chance that it begins at a random byte.
    pub fn new(rom: &[u8], found: usize, odds: f64) -> Self {
        Self {
            found,
            expected: rom.len() as f64 * odds,
        }
    }

    /// Too much for chance, even in files with more of these bytes than usual.
    pub fn is_sure(&self) -> bool {
        self.found as f64 >= 2.0 + 4.0 * self.expected
    }

    pub fn is_any(&self) -> bool {
        self.found as f64 > self.expected
    }

    /// To compare kinds of cartridges that touch more and fewer addresses.
    pub fn weight(&self) -> f64 {
        self.found as f64 / (1.0 + self.expected)
    }

    pub fn stronger(self, other: Self) -> Self {
        if other.weight() > self.weight() {
            other
        } else {
            self
        }
    }

    /// For cartridges on which a program needs both.
    pub fn weaker(self, other: Self) -> Self {
        if other.weight() < self.weight() {
            other
        } else {
            self
        }
    }
}

/// How often one of the instructions has an address that `wanted` accepts.
pub fn count(rom: &[u8], opcodes: &[u8], wanted: impl Fn(u16) -> bool) -> usize {
    rom.windows(3)
        .filter(|code| {
            opcodes.contains(&code[0]) && wanted(u16::from_le_bytes([code[1], code[2]]) & 0x1FFF)
        })
        .count()
}

/// The instructions with one of the addresses from `first` to `last`.
pub fn uses(rom: &[u8], opcodes: &[u8], first: u16, last: u16) -> Evidence {
    let found = count(rom, opcodes, |address| (first..=last).contains(&address));
    let addresses = f64::from(last - first + 1) * MIRRORS;
    let odds = opcodes.len() as f64 / 256.0 * addresses / 65_536.0;
    Evidence::new(rom, found, odds)
}

/// Touches of a row of addresses, each of which switches to another bank. An index is usually
/// the bank's number, added to the first.
pub fn touches(rom: &[u8], first: u16, last: u16) -> Evidence {
    uses(rom, ABSOLUTE, first, last).stronger(uses(rom, INDEXED, first, first))
}

/// Stores to an address in the zero page.
pub fn stores_to(rom: &[u8], address: u8) -> Evidence {
    let found = rom.windows(2);
    let found = found.filter(|code| matches!(code[0], 0x84..=0x86) && code[1] == address);
    Evidence::new(rom, found.count(), 3.0 / 65_536.0)
}

/// Calls to an address whose highest digit is this one.
pub fn calls(rom: &[u8], digit: u8) -> Evidence {
    let found = rom.windows(3);
    let found = found.filter(|code| code[0] == 0x20 && code[2] >> 4 == digit);
    Evidence::new(rom, found.count(), 1.0 / 4096.0)
}

pub fn contains(rom: &[u8], bytes: &[u8]) -> bool {
    rom.windows(bytes.len()).any(|part| part == bytes)
}
