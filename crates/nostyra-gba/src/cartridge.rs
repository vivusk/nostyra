//! The game file: what it is and what else the cartridge has.

use crate::backup::Kind;

/// The largest cartridge, and the most backup memory.
pub const MAX_ROM: usize = 32 << 20;
pub const MAX_BACKUP: usize = 128 << 10;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CartridgeError {
    #[error("the file is too short for a Game Boy Advance game")]
    TooShort,
    #[error("the file is larger than any Game Boy Advance cartridge")]
    TooLong,
}

pub struct Cartridge {
    pub rom: Vec<u8>,
    pub backup: Kind,
    pub has_clock: bool,
}

/// What Nintendo's libraries leave in the file, and the memory each is made for.
const LIBRARIES: [(&[u8], Kind); 6] = [
    (b"EEPROM_V", Kind::Eeprom),
    (b"SRAM_V", Kind::Sram),
    (b"SRAM_F_V", Kind::Sram),
    (b"FLASH_V", Kind::Flash64),
    (b"FLASH512_V", Kind::Flash64),
    (b"FLASH1M_V", Kind::Flash128),
];
/// The library for the clock.
const CLOCK_LIBRARY: &[u8] = b"SIIRTC_V";

impl Cartridge {
    pub fn parse(data: &[u8]) -> Result<Self, CartridgeError> {
        if data.len() < 0xC0 {
            return Err(CartridgeError::TooShort);
        }
        if data.len() > MAX_ROM {
            return Err(CartridgeError::TooLong);
        }
        let mut rom = data.to_vec();
        rom.resize(data.len().next_multiple_of(4), 0);
        // The names stand at word boundaries.
        let words = || rom.as_chunks::<4>().0.iter().enumerate();
        let has = |name: &[u8]| {
            words().any(|(at, word)| *word == name[..4] && rom[4 * at..].starts_with(name))
        };
        // Homebrew may have SRAM without saying so. Where there is nothing, nothing is ever
        // written, and no file comes from it.
        let mut backup = Kind::Sram;
        for (at, word) in words() {
            if !matches!(word, b"EEPR" | b"SRAM" | b"FLAS") {
                continue;
            }
            let found = LIBRARIES
                .iter()
                .find(|(name, _)| rom[4 * at..].starts_with(name));
            if let Some(&(_, kind)) = found {
                backup = kind;
                break;
            }
        }
        let has_clock = has(CLOCK_LIBRARY);
        Ok(Self {
            backup,
            has_clock,
            rom,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(name: &[u8]) -> Vec<u8> {
        let mut rom = vec![0; 0x400];
        rom[0x200..0x200 + name.len()].copy_from_slice(name);
        rom
    }

    #[test]
    fn finds_the_backup_memory() -> Result<(), CartridgeError> {
        for (name, kind) in [
            (&b"EEPROM_V124"[..], Kind::Eeprom),
            (b"SRAM_V113", Kind::Sram),
            (b"SRAM_F_V100", Kind::Sram),
            (b"FLASH_V126", Kind::Flash64),
            (b"FLASH512_V131", Kind::Flash64),
            (b"FLASH1M_V102", Kind::Flash128),
            (b"nothing", Kind::Sram),
        ] {
            assert_eq!(Cartridge::parse(&with(name))?.backup, kind);
        }
        assert!(Cartridge::parse(&with(b"SIIRTC_V001"))?.has_clock);
        Ok(())
    }

    #[test]
    fn refuses_what_cannot_be_a_game() {
        assert_eq!(
            Cartridge::parse(&[0; 100]).err(),
            Some(CartridgeError::TooShort)
        );
        let long = vec![0; MAX_ROM + 1];
        assert_eq!(Cartridge::parse(&long).err(), Some(CartridgeError::TooLong));
    }
}
