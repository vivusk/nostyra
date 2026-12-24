//! ROM image parsing: copier header, internal header, mapping mode, region.

use thiserror::Error;

/// Largest ROM the address space can hold (ExHiROM games reach 6 MiB).
pub const MAX_ROM: usize = 8 << 20;
/// Largest battery RAM the memory map reserves.
pub const MAX_SRAM: usize = 256 << 10;
const MIN_ROM: usize = 0x8000;

/// Why a ROM cannot be played.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CartridgeError {
    #[error("ROM size {0} bytes is outside the supported range")]
    Size(usize),
    #[error("unknown cartridge chip type {0:#04x}")]
    Chip(u8),
    #[error("the cartridge's chip needs its firmware file {0}")]
    Firmware(&'static str),
}

/// How the cartridge wires ROM and SRAM to the CPU bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapping {
    LoRom,
    HiRom,
    ExHiRom,
}

/// The coprocessor inside the cartridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind {
    None,
    Dsp1,
    Dsp2,
    Dsp3,
    Dsp4,
    SuperFx,
    Obc1,
    Sa1,
    Sdd1,
    Srtc,
    Spc7110,
    /// SPC7110 with a real-time clock.
    Spc7110Rtc,
    Cx4,
    St010,
    St011,
    St018,
}

impl ChipKind {
    /// Name and size of the program file that a chip cannot run without.
    pub const fn firmware(self) -> Option<(&'static str, usize)> {
        match self {
            Self::Dsp4 => Some(("dsp4.rom", 0x2000)),
            Self::St011 => Some(("st011.rom", 0xD000)),
            Self::St018 => Some(("st018.rom", 0x2_8000)),
            _ => None,
        }
    }
}

/// A validated ROM without copier header.
#[derive(Debug)]
pub struct Cartridge {
    pub rom: Vec<u8>,
    pub mapping: Mapping,
    pub chip: ChipKind,
    /// The chip's own program, for the chips that need one.
    pub firmware: Vec<u8>,
    pub sram_size: usize,
    pub pal: bool,
}

impl Cartridge {
    /// Parses a ROM file (`.sfc`, or `.smc` with a 512-byte copier header). A chip's
    /// firmware may follow the ROM in the same file; otherwise `find_firmware` is asked for
    /// it by name.
    pub fn parse(
        file: &[u8],
        find_firmware: impl FnOnce(&str) -> Option<Vec<u8>>,
    ) -> Result<Self, CartridgeError> {
        let rom = if file.len() % 0x8000 == 512 {
            &file[512..]
        } else {
            file
        };
        if rom.len() < MIN_ROM || rom.len() > MAX_ROM {
            return Err(CartridgeError::Size(file.len()));
        }
        let candidates = [
            (Mapping::LoRom, 0x7FC0),
            (Mapping::HiRom, 0xFFC0),
            (Mapping::ExHiRom, 0x40_FFC0),
        ];
        // `max_by_key` keeps the last maximum: reversed, so LoROM wins a tie.
        let (mapping, at) = candidates
            .into_iter()
            .rev()
            .max_by_key(|&(mapping, at)| header_score(rom, mapping, at))
            .unwrap_or((Mapping::LoRom, 0x7FC0));
        let header = &rom[at..at + 0x40];
        let chip = detect_chip(header, rom.len())?;
        let (rom, firmware) = match chip.firmware() {
            None => (rom, Vec::new()),
            Some((_, size)) if rom.len() > size && (rom.len() - size).is_power_of_two() => {
                let (rom, firmware) = rom.split_at(rom.len() - size);
                (rom, firmware.to_vec())
            }
            Some((name, size)) => match find_firmware(name) {
                Some(firmware) if firmware.len() == size => (rom, firmware),
                _ => return Err(CartridgeError::Firmware(name)),
            },
        };
        Ok(Self {
            rom: rom.to_vec(),
            mapping,
            chip,
            firmware,
            sram_size: sram_size(rom, at, chip),
            pal: matches!(header[0x19], 0x02..=0x0C | 0x11),
        })
    }
}

fn header_score(rom: &[u8], mapping: Mapping, at: usize) -> i32 {
    let Some(header) = rom.get(at..at + 0x40) else {
        return i32::MIN;
    };
    let word = |i: usize| u16::from_le_bytes([header[i], header[i + 1]]);
    let reset = word(0x3C);
    if reset < 0x8000 {
        return -100;
    }
    let mut score = 0;
    if word(0x1C) ^ word(0x1E) == 0xFFFF {
        score += 8;
    }
    // Bit 4 is the ROM speed. 2, 3 and A are the S-DD1, SA-1 and SPC7110 layouts.
    let map_modes: &[u8] = match mapping {
        Mapping::LoRom => &[0x20, 0x22, 0x23],
        Mapping::HiRom => &[0x21, 0x2A],
        Mapping::ExHiRom => &[0x25],
    };
    if map_modes.contains(&(header[0x15] & 0xEF)) {
        score += 4;
    }
    // Typical first opcodes of a reset handler: SEI, CLC, SEC, STZ, JMP, JML.
    let entry = (at & !0x7FFF) + usize::from(reset & 0x7FFF);
    if matches!(
        rom.get(entry),
        Some(0x78 | 0x18 | 0x38 | 0x9C | 0x4C | 0x5C)
    ) {
        score += 4;
    }
    if header[..21].iter().all(|c| (0x20..0x7F).contains(c)) {
        score += 1;
    }
    score
}

fn detect_chip(header: &[u8], rom_size: usize) -> Result<ChipKind, CartridgeError> {
    let (map, kind, maker) = (header[0x15], header[0x16], header[0x1A]);
    if kind & 0x0F < 3 {
        return Ok(ChipKind::None);
    }
    Ok(match kind >> 4 {
        // The four DSP programs share these header values. Board speed and maker tell the
        // single games of DSP-2, DSP-3 and DSP-4 apart.
        0 if kind == 3 && map == 0x30 => ChipKind::Dsp4,
        0 if kind == 5 && map == 0x30 && maker == 0xB2 => ChipKind::Dsp3,
        0 if kind == 5 && map == 0x20 => ChipKind::Dsp2,
        0 => ChipKind::Dsp1,
        1 => ChipKind::SuperFx,
        2 => ChipKind::Obc1,
        3 => ChipKind::Sa1,
        4 => ChipKind::Sdd1,
        5 => ChipKind::Srtc,
        0xF => match (map & 0x0F, kind) {
            (0xA, 0xF9) => ChipKind::Spc7110Rtc,
            (0xA, _) => ChipKind::Spc7110,
            (_, 0xF3) => ChipKind::Cx4,
            (_, 0xF6) if rom_size >= 1 << 20 => ChipKind::St010,
            (_, 0xF6) => ChipKind::St011,
            (_, 0xF5) => ChipKind::St018,
            _ => return Err(CartridgeError::Chip(kind)),
        },
        _ => return Err(CartridgeError::Chip(kind)),
    })
}

/// Cartridge RAM in bytes, including RAM that works for a chip.
fn sram_size(rom: &[u8], header_at: usize, chip: ChipKind) -> usize {
    let header = &rom[header_at..header_at + 0x40];
    match chip {
        ChipKind::Obc1 | ChipKind::Spc7110 | ChipKind::Spc7110Rtc => 0x2000,
        // The chip's own battery-backed data RAM.
        ChipKind::St010 | ChipKind::St011 => 0x1000,
        // Only the later headers give this size. Without one the chip gets 32 KiB, like in
        // Snes9x: the two must agree, or they could not share a game's save file.
        ChipKind::SuperFx => match (header[0x1A], rom.get(header_at.wrapping_sub(3))) {
            (0x33, Some(&n)) => 1024 << n.clamp(5, 7),
            _ => 0x8000,
        },
        // The size counts even if the header claims a cartridge without RAM: some home-made
        // ROMs and hacks get that byte wrong.
        _ => match header[0x18] {
            0 => 0,
            n => (1024 << n.min(8)).min(MAX_SRAM),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom(kind: u8) -> Vec<u8> {
        let mut rom = vec![0; 0x10000];
        rom[0x7FC0..0x7FD5].fill(b' ');
        rom[0x7FD5] = 0x20;
        rom[0x7FD6] = kind;
        rom[0x7FD8] = 3;
        rom[0x7FDC..0x7FE0].copy_from_slice(&[0xFF, 0xFF, 0, 0]);
        rom[0x7FFC..0x7FFE].copy_from_slice(&[0, 0x80]);
        rom
    }

    #[test]
    fn detects_lorom_with_and_without_copier_header() {
        let plain = Cartridge::parse(&rom(2), |_| None).unwrap();
        assert_eq!((plain.mapping, plain.sram_size), (Mapping::LoRom, 8192));
        let mut headered = vec![0; 512];
        headered.extend(rom(2));
        assert_eq!(
            Cartridge::parse(&headered, |_| None).unwrap().rom,
            plain.rom
        );
    }

    #[test]
    fn refuses_bad_sizes_and_unsupported_chips() {
        assert_eq!(
            Cartridge::parse(&[0; 100], |_| None).unwrap_err(),
            CartridgeError::Size(100)
        );
        assert_eq!(
            Cartridge::parse(&rom(0xA3), |_| None).unwrap_err(),
            CartridgeError::Chip(0xA3)
        );
    }

    #[test]
    fn takes_firmware_from_a_file_or_the_end_of_the_rom() {
        let mut dsp4 = rom(3);
        dsp4[0x7FD5] = 0x30;
        assert_eq!(
            Cartridge::parse(&dsp4, |_| None).unwrap_err(),
            CartridgeError::Firmware("dsp4.rom")
        );
        let from_file =
            Cartridge::parse(&dsp4, |name| (name == "dsp4.rom").then(|| vec![7; 0x2000]));
        assert_eq!(from_file.unwrap().firmware, [7; 0x2000]);
        let mut joined = dsp4.clone();
        joined.extend([9; 0x2000]);
        let joined = Cartridge::parse(&joined, |_| None).unwrap();
        assert_eq!((joined.rom, joined.firmware), (dsp4, vec![9; 0x2000]));
    }

    #[test]
    fn names_the_chip_from_the_header() {
        let chip = |map: u8, kind: u8, maker: u8| {
            let mut rom = rom(kind);
            (rom[0x7FD5], rom[0x7FDA]) = (map, maker);
            Cartridge::parse(&rom, |_| Some(vec![0; 0x2000]))
                .unwrap()
                .chip
        };
        assert_eq!(chip(0x20, 0x02, 1), ChipKind::None);
        assert_eq!(chip(0x20, 0x13, 1), ChipKind::SuperFx);
        assert_eq!(chip(0x23, 0x35, 1), ChipKind::Sa1);
        assert_eq!(chip(0x30, 0x03, 1), ChipKind::Dsp4);
        assert_eq!(chip(0x30, 0x05, 0xB2), ChipKind::Dsp3);
        assert_eq!(chip(0x20, 0x03, 1), ChipKind::Dsp1);
        assert_eq!(chip(0x20, 0xF3, 1), ChipKind::Cx4);
    }

    /// The sizes Snes9x reports for the same headers.
    #[test]
    fn save_files_are_as_long_as_those_of_snes9x() {
        let size = |kind: u8, ram: u8, maker: u8, expansion: u8| {
            let mut rom = rom(kind);
            (rom[0x7FBD], rom[0x7FD8], rom[0x7FDA]) = (expansion, ram, maker);
            Cartridge::parse(&rom, |_| None).unwrap().sram_size
        };
        for (ram, bytes) in [(0, 0), (1, 2048), (3, 8192), (5, 32768), (7, 131_072)] {
            for kind in [0x00, 0x01, 0x02, 0x05, 0x35, 0x45] {
                assert_eq!(size(kind, ram, 1, 0), bytes, "type {kind:02x}, size {ram}");
            }
        }
        for kind in [0x13, 0x14, 0x15, 0x1A] {
            for ram in [0, 5, 6] {
                assert_eq!(size(kind, ram, 1, 0), 32768);
            }
            assert_eq!(size(kind, 0, 0x33, 5), 32768);
            assert_eq!(size(kind, 0, 0x33, 6), 65536);
        }
        assert_eq!(size(0x25, 3, 1, 0), 8192);
    }
}
