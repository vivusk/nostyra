//! What the cartridge header says: chip, memory sizes, and which console it is for.

use thiserror::Error;

pub const ROM_BANK: usize = 0x4000;
pub const RAM_BANK: usize = 0x2000;
/// The most battery RAM any cartridge has.
pub const MAX_RAM: usize = 0x2_0000;
const HEADER_END: usize = 0x150;
const LARGEST_ROM: usize = 0x80_0000;
/// Start of the logo every licensed cartridge carries at 0x104.
const LOGO_START: [u8; 4] = [0xCE, 0xED, 0x66, 0x66];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CartridgeError {
    #[error("the file has {0} bytes, which is no Game Boy cartridge")]
    Size(usize),
    #[error("cartridge type {0:#04x} is not supported")]
    Unsupported(u8),
}

/// The chip that switches banks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    None,
    Mbc1,
    /// MBC1 wired for collections of 256 KiB games.
    Mbc1Collection,
    Mbc2,
    Mbc3,
    Mbc5,
    Mbc5Rumble,
    /// With a tilt sensor.
    Mbc7,
    Mmm01,
    HuC1,
    HuC3,
    Camera,
}

pub struct Cartridge {
    /// Padded to a power of two, at least 32 KiB.
    pub rom: Vec<u8>,
    /// Where the file begins in `rom`: not at 0 if the file was in the wrong order.
    pub file_start: usize,
    pub chip: Chip,
    pub has_clock: bool,
    /// Bytes of cartridge RAM, as large as mGBA makes the `.srm` file.
    pub ram_size: usize,
    /// Made for the Game Boy Color, exclusively or not.
    pub color: bool,
}

impl Cartridge {
    pub fn parse(data: &[u8]) -> Result<Self, CartridgeError> {
        if !(HEADER_END..=LARGEST_ROM).contains(&data.len()) {
            return Err(CartridgeError::Size(data.len()));
        }
        let mut rom = data.to_vec();
        rom.resize(data.len().next_power_of_two().max(2 * ROM_BANK), 0xFF);
        // MMM01 starts up in the last 32 KiB, so that is where its header lies.
        let last = rom.len() - 2 * ROM_BANK;
        let is_mmm01 = |at: usize| has_logo(&rom, at) && matches!(rom[at + 0x147], 0x0B..=0x0D);
        let (at_end, at_start) = (is_mmm01(last), is_mmm01(0));
        let swapped = at_start && !at_end;
        if swapped {
            // Read from the cartridge without that in mind, the last 32 KiB came first.
            rom.rotate_left(2 * ROM_BANK);
        }
        let header = if at_start || at_end { last } else { 0 };
        let kind = rom[header + 0x147];
        let chip = match kind {
            0x00 | 0x08 | 0x09 => Chip::None,
            0x01..=0x03 if is_collection(&rom) => Chip::Mbc1Collection,
            0x01..=0x03 => Chip::Mbc1,
            0x05 | 0x06 => Chip::Mbc2,
            0x0B..=0x0D => Chip::Mmm01,
            0x0F..=0x13 => Chip::Mbc3,
            0x19..=0x1B => Chip::Mbc5,
            0x1C..=0x1E => Chip::Mbc5Rumble,
            0x22 => Chip::Mbc7,
            0xFC => Chip::Camera,
            0xFE => Chip::HuC3,
            0xFF => Chip::HuC1,
            other => return Err(CartridgeError::Unsupported(other)),
        };
        let ram_size = match (chip, rom[header + 0x149]) {
            // 512 half bytes, and the tilt cartridge's EEPROM.
            (Chip::Mbc2 | Chip::Mbc7, _) => 0x100,
            (Chip::Camera, 0) => RAM_BANK,
            (_, 0) => 0,
            (_, 3) => 4 * RAM_BANK,
            (_, 4) => 16 * RAM_BANK,
            (_, 5) => 8 * RAM_BANK,
            _ => RAM_BANK,
        };
        Ok(Self {
            chip,
            file_start: if swapped { last } else { 0 },
            has_clock: matches!(kind, 0x0F | 0x10),
            ram_size,
            color: rom[header + 0x143] & 0x80 != 0,
            rom,
        })
    }
}

fn has_logo(rom: &[u8], at: usize) -> bool {
    rom[at + 0x104..].starts_with(&LOGO_START)
}

/// Collections have a complete game, with its own logo, in each quarter.
fn is_collection(rom: &[u8]) -> bool {
    rom.len() == 0x10_0000 && has_logo(rom, 0x4_0000) && has_logo(rom, 0x8_0000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(kind: u8, ram: u8, size: usize) -> Vec<u8> {
        let mut rom = vec![0; size];
        (rom[0x147], rom[0x149]) = (kind, ram);
        rom
    }

    #[test]
    fn unknown_chips_and_other_files_are_refused() {
        // Known kinds without support: MBC6, TAMA5; the rest was never sold.
        for kind in [0x20, 0xFD, 0x04, 0x42] {
            let found = Cartridge::parse(&header(kind, 0, 0x8000)).err();
            assert_eq!(found, Some(CartridgeError::Unsupported(kind)));
        }
        for size in [0, 0x14F, LARGEST_ROM + 1] {
            assert!(Cartridge::parse(&vec![0; size]).is_err());
        }
    }

    /// Sizes mGBA reports for the same headers.
    #[test]
    fn battery_ram_is_as_large_as_in_mgba() {
        let size = |kind, ram| {
            Cartridge::parse(&header(kind, ram, 0x8000))
                .unwrap()
                .ram_size
        };
        for kind in [0x00, 0x03, 0x10, 0x13, 0x1B, 0x1E, 0xFE, 0xFF] {
            let sizes = [0, 1, 2, 3, 4, 5].map(|ram| size(kind, ram));
            assert_eq!(sizes, [0, 0x2000, 0x2000, 0x8000, 0x2_0000, 0x1_0000]);
        }
        assert_eq!([size(6, 0), size(6, 3), size(0x22, 0)], [0x100; 3]);
        assert_eq!([size(0xFC, 0), size(0xFC, 4)], [0x2000, 0x2_0000]);
    }

    #[test]
    fn collections_are_told_from_plain_games() {
        let mut rom = header(1, 0, 0x10_0000);
        assert_eq!(Cartridge::parse(&rom).unwrap().chip, Chip::Mbc1);
        for quarter in 0..4 {
            let at = quarter * 0x4_0000 + 0x104;
            rom[at..at + 4].copy_from_slice(&LOGO_START);
        }
        assert_eq!(Cartridge::parse(&rom).unwrap().chip, Chip::Mbc1Collection);
        // MMM01 has its header at the end.
        let last = 0x10_0000 - 0x8000;
        rom[last + 0x104..last + 0x108].copy_from_slice(&LOGO_START);
        rom[last + 0x147] = 0x0D;
        assert_eq!(Cartridge::parse(&rom).unwrap().chip, Chip::Mmm01);
    }

    #[test]
    fn a_menu_at_the_start_of_the_file_goes_to_the_end() {
        let mut rom = header(0x0D, 2, 0x8_0000);
        rom[0x104..0x108].copy_from_slice(&LOGO_START);
        rom[0x8000] = 7;
        let cartridge = Cartridge::parse(&rom).unwrap();
        assert_eq!((cartridge.chip, cartridge.ram_size), (Chip::Mmm01, 0x2000));
        assert_eq!((cartridge.rom[0], cartridge.rom[0x7_8147]), (7, 0x0D));
    }
}
