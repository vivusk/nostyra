//! Files and the cartridge: a ROM that is read byte by byte through a shift register for the
//! page and a counter.

use nostyra_core_kit::state_fields;

use crate::boot;
use crate::eeprom::Kind;
use crate::picture::Rotation;

const HEADER: usize = 64;
/// The shift register has 8 bits, the counter 11.
const PAGES: usize = 0x100;
const LARGEST_PAGE: usize = 0x800;

/// Why a file cannot be run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Damaged,
    /// The encrypted loader is missing or wrong: the console would not start it either.
    NoLoader,
    /// Banks or a size that this core does not know.
    Unsupported,
}

/// What there is to run.
#[derive(Debug)]
pub struct Content {
    pub cartridge: Rom,
    pub eeprom: Option<Kind>,
    pub rotation: Rotation,
    /// A program that is put into memory directly, without a cartridge.
    pub program: Option<Program>,
}

#[derive(Debug)]
pub struct Program {
    pub address: u16,
    pub code: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct Rom {
    /// By chip select (RCART0, RCART1) and the level of AUDIN, which some boards use as one
    /// more address line.
    banks: [[Vec<u8>; 2]; 2],
}

impl Rom {
    fn single(data: &[u8], page: usize) -> Option<Self> {
        Self::split(data, [page, 0], false)
    }

    /// Takes the banks one after the other: first both for a low AUDIN, then those for a high
    /// one. A short file ends in erased bytes.
    fn split(data: &[u8], pages: [usize; 2], with_audin: bool) -> Option<Self> {
        if pages
            .iter()
            .any(|&page| page > LARGEST_PAGE || !(page == 0 || page.is_power_of_two()))
        {
            return None;
        }
        let mut rom = Self::default();
        let mut rest = data;
        for audin in 0..2 {
            for (banks, page) in rom.banks.iter_mut().zip(pages) {
                if audin == 1 && !with_audin {
                    banks[1] = banks[0].clone();
                    continue;
                }
                let (now, later) = rest.split_at(rest.len().min(page * PAGES));
                banks[audin] = now.to_vec();
                banks[audin].resize(page * PAGES, 0xFF);
                rest = later;
            }
        }
        Some(rom)
    }

    fn has_loader(&self) -> bool {
        let first = &self.banks[0][0];
        boot::decrypt(|at| first.get(at).copied().unwrap_or(0xFF)).is_some()
    }

    fn read(&self, line: usize, audin: bool, page: u8, count: u16) -> u8 {
        let bank = &self.banks[line][usize::from(audin)];
        let size = bank.len() / PAGES;
        if size == 0 {
            return 0xFF;
        }
        let at = usize::from(page) * size + (usize::from(count) & (size - 1));
        bank[at & (bank.len() - 1)]
    }
}

/// Checksums of all known cartridges without a header that are played upright.
const TURNED: [(u32, Rotation); 6] = [
    (0x9750_1709, Rotation::Right), // Centipede
    (0x7F0E_C7AD, Rotation::Left),  // Gauntlet - The Third Encounter
    (0xA536_49F1, Rotation::Left),  // Klax
    (0x0271_B6E9, Rotation::Right), // Lexis
    (0x006F_D398, Rotation::Right), // NFL Football
    (0x689F_31A4, Rotation::Right), // Raiden
];

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            crc >> 1 ^ if crc & 1 != 0 { 0xEDB8_8320 } else { 0 }
        })
    })
}

impl Content {
    /// The kind of file shows in what it contains; names are not reliable.
    pub fn parse(data: &[u8]) -> Result<Self, Refusal> {
        if data.starts_with(b"LYNX") {
            Self::with_header(data)
        } else if data.get(6..10) == Some(b"BS93") {
            Self::program(data)
        } else {
            Self::raw(data)
        }
    }

    fn with_header(data: &[u8]) -> Result<Self, Refusal> {
        let (header, data) = data.split_at_checked(HEADER).ok_or(Refusal::Damaged)?;
        let page = |at: usize| usize::from(u16::from_le_bytes([header[at], header[at + 1]]));
        let with_audin = header[59] & 1 != 0;
        let cartridge = Rom::split(data, [page(4), page(6)], with_audin)
            .filter(|_| page(4) != 0)
            .ok_or(Refusal::Unsupported)?;
        if !cartridge.has_loader() {
            return Err(Refusal::NoLoader);
        }
        Ok(Self {
            cartridge,
            eeprom: Kind::of_header(header[60]).ok_or(Refusal::Unsupported)?,
            rotation: match header[58] {
                1 => Rotation::Left,
                2 => Rotation::Right,
                _ => Rotation::None,
            },
            program: None,
        })
    }

    /// The bare content of a cartridge. The size tells how long the pages are.
    fn raw(data: &[u8]) -> Result<Self, Refusal> {
        let page = data.len().div_ceil(PAGES).next_power_of_two().max(PAGES);
        let cartridge = Rom::single(data, page).ok_or(Refusal::Unsupported)?;
        if !cartridge.has_loader() {
            return Err(Refusal::NoLoader);
        }
        let crc = crc32(data);
        let turned = TURNED.iter().find(|(known, _)| *known == crc);
        Ok(Self {
            cartridge,
            eeprom: None,
            rotation: turned.map_or(Rotation::None, |(_, rotation)| *rotation),
            program: None,
        })
    }

    /// Homebrew that a loader puts into memory: a jump over the rest of the header, the
    /// address and the length with the header, both with the high byte first, and "BS93".
    fn program(data: &[u8]) -> Result<Self, Refusal> {
        const HEADER: usize = 10;
        let word = |at: usize| u16::from_be_bytes([data[at], data[at + 1]]);
        let (address, length) = (word(2), usize::from(word(4)));
        let code = data.get(HEADER..length).ok_or(Refusal::Damaged)?;
        if code.is_empty() || usize::from(address) + code.len() > 0x1_0000 {
            return Err(Refusal::Damaged);
        }
        Ok(Self {
            cartridge: Rom::default(),
            eeprom: None,
            rotation: Rotation::None,
            program: Some(Program {
                address,
                code: code.to_vec(),
            }),
        })
    }
}

/// The address registers on the cartridge's side.
#[derive(Default)]
pub struct Address {
    pub page: u8,
    pub count: u16,
    strobe: bool,
}

state_fields!(Address: page, count, strobe);

impl Address {
    /// The strobe clocks a bit of the page in when it rises, and holds the counter at zero.
    pub fn strobe(&mut self, strobe: bool, data: bool) {
        if strobe && !self.strobe {
            self.page = self.page << 1 | u8::from(data);
        }
        if strobe {
            self.count = 0;
        }
        self.strobe = strobe;
    }

    pub fn read(&self, rom: &Rom, line: usize, audin: bool) -> u8 {
        rom.read(line, audin, self.page, self.count)
    }

    /// The byte that comes `offset` accesses later on the first select line.
    pub fn read_ahead(&self, rom: &Rom, offset: u16) -> u8 {
        rom.read(0, false, self.page, self.count.wrapping_add(offset))
    }

    pub fn repair(&mut self) {
        self.count &= LARGEST_PAGE as u16 - 1;
    }

    /// Any access, reading or writing, moves on to the next byte.
    pub fn advance(&mut self) {
        if !self.strobe {
            self.count = (self.count + 1) & (LARGEST_PAGE as u16 - 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CART: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.lnx");
    const PROGRAM: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.o");

    #[test]
    fn all_kinds_of_files_are_recognized() {
        let cart = Content::parse(CART).expect("a cartridge with a header");
        assert_eq!(cart.rotation, Rotation::Left);
        assert!(cart.eeprom.is_some() && cart.program.is_none());
        let raw = Content::parse(&CART[HEADER..]).expect("a bare cartridge");
        assert_eq!(raw.rotation, Rotation::None);
        let program = Content::parse(PROGRAM).expect("a program");
        assert!(program.program.is_some());
    }

    #[test]
    fn what_cannot_run_is_refused() {
        let refusal = |data: &[u8]| Content::parse(data).err();
        assert_eq!(refusal(&[]), Some(Refusal::NoLoader));
        assert_eq!(refusal(b"LYNX"), Some(Refusal::Damaged));
        assert_eq!(refusal(&[0; 0x20000]), Some(Refusal::NoLoader));
        assert_eq!(
            refusal(&PROGRAM[..PROGRAM.len() - 1]),
            Some(Refusal::Damaged)
        );
        assert_eq!(refusal(&vec![0; 0x10_0000]), Some(Refusal::Unsupported));
        let mut odd = CART.to_vec();
        odd[4..6].copy_from_slice(&300u16.to_le_bytes());
        assert_eq!(refusal(&odd), Some(Refusal::Unsupported));
    }

    #[test]
    fn banks_come_in_the_order_of_the_file() {
        const BANK: usize = 0x100 * PAGES;
        let data: Vec<u8> = (0..4 * BANK).map(|at| (at / BANK) as u8).collect();
        let read = |rom: &Rom, line, audin| rom.read(line, audin, 7, 7);
        let all =
            |rom| [(0, false), (1, false), (0, true), (1, true)].map(|(l, a)| read(&rom, l, a));
        let rom = Rom::split(&data, [0x100; 2], true).expect("normal sizes");
        assert_eq!(all(rom), [0, 1, 2, 3]);
        let rom = Rom::split(&data, [0x100; 2], false).expect("normal sizes");
        assert_eq!(all(rom), [0, 1, 0, 1]);
    }

    #[test]
    fn pages_and_counter_address_the_rom() {
        let data: Vec<u8> = (0..0x20000u32).map(|at| (at >> 9 ^ at) as u8).collect();
        let rom = Rom::single(&data, 0x200).expect("a normal size");
        let mut address = Address::default();
        for bit in (0..8).rev() {
            address.strobe(true, 0xA5 >> bit & 1 != 0);
            address.strobe(false, false);
        }
        for at in 0..0x201 {
            let expected = data[0xA5 << 9 | at & 0x1FF];
            assert_eq!(address.read(&rom, 0, false), expected, "{at}");
            assert_eq!(address.read(&rom, 1, false), 0xFF);
            address.advance();
        }
    }
}
