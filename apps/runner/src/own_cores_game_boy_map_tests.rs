//! What achievements see of a Game Boy game that switches banks: `nostyra_gb` against mGBA,
//! byte for byte, on a cartridge built here. Runs and is skipped like
//! `own_cores_achievements_suite_tests`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::sync::PoisonError;

use crate::own_cores_achievements_suite_tests::{listed, Table, OTHER_CONTENTS};
use crate::ra_memory_regions_real_core_tests::check_rom;
use crate::runner_real_core_suite::{repo, CORE_LOCK};

const BANK: usize = 0x4000;
const MBC5: u8 = 0x19;
const MMM01: u8 = 0x0B;

/// Differences that the test ROM does not have, on top of `OTHER_CONTENTS`.
const MORE: Table = &[
    // Our start-up program ends at another moment.
    ("gb", 0xFF04..0xFF05),
    // Nobody asked for buttons yet.
    ("gbc", 0xFF00..0xFF01),
];

/// 128 KiB whose banks are filled with 0x80 and their number.
fn cartridge(system: &str, chip: u8) -> Vec<u8> {
    let test_rom = repo(&format!("test-assets/roms/nostyra-test.{system}"));
    let header = std::fs::read(test_rom).unwrap()[0x100..0x150].to_vec();
    let mut rom: Vec<u8> = (0..8).flat_map(|bank| [0x80 | bank; BANK]).collect();
    #[rustfmt::skip]
    let program = [
        0xF3,                         // DI
        0x3E, 3, 0xEA, 0x00, 0x20,    // ROM bank 3
        0xF0, 0x44, 0xFE, 0x90, 0x20, 0xFA, // wait for line 144
        0xAF, 0xE0, 0x40,             // LCD off
        0x3E, 0x11, 0xEA, 0x23, 0x81, // $8123 = $11
        0x3E, 1, 0xE0, 0x4F,          // video memory bank 1, only on the Color
        0x3E, 0x22, 0xEA, 0x23, 0x81, // $8123 = $22
        0x3E, 0x33, 0xEA, 0x9F, 0xFE, // $FE9F = $33
        0x3E, 0x44, 0xE0, 0xFE,       // $FFFE = $44
        0x3E, 0x15, 0xE0, 0xFF,       // IE = $15
        0x3E, 0x5A, 0xE0, 0x42,       // SCY = $5A
        0x18, 0xFE,
    ];
    // MMM01 begins with its last two banks; mGBA wants a header in the first one, too.
    let menu = if chip == MMM01 { 6 * BANK } else { 0 };
    for start in [0, menu] {
        let bank = &mut rom[start..][..BANK];
        bank[0x100..0x150].copy_from_slice(&header);
        bank[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]);
        bank[0x147..0x14A].copy_from_slice(&[chip, 2, 0]);
        bank[0x14D] = bank[0x134..0x14D]
            .iter()
            .fold(0_u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
        bank[0x150..][..program.len()].copy_from_slice(&program);
    }
    rom
}

fn check(system: &str, chip: u8) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(format!("banks.{system}"));
    std::fs::write(&path, cartridge(system, chip)).unwrap();
    let ours = match check_rom(system, Some("nostyra_gb"), &path, &[], None) {
        Ok(ours) => ours,
        Err(reason) => return println!("{system}: skipped ({reason})"),
    };
    // The first two banks of the file, whichever the game chose.
    assert_eq!((ours[0x200], ours[0x3FFF]), (Some(0x80), Some(0x80)));
    assert_eq!((ours[0x4000], ours[0x7FFF]), (Some(0x81), Some(0x81)));
    // Video memory bank 0: the Game Boy has no other.
    let video = if system == "gbc" { 0x11 } else { 0x22 };
    assert_eq!(ours[0x8123], Some(video), "{system}");
    // Nothing follows the sprites, neither their neighbours in our memory nor zeros.
    assert_eq!(ours[0xFE9F], Some(0x33), "{system}");
    assert!(ours[0xFEA0..0xFF00].iter().all(Option::is_none), "{system}");
    // The last byte of high RAM, and the register behind it.
    assert_eq!((ours[0xFFFE], ours[0xFFFF]), (Some(0x44), Some(0x15)));
    assert_eq!(ours[0xFF42], Some(0x5A), "{system}");

    match check_rom(system, None, &path, &[], None) {
        Ok(theirs) => {
            for (address, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
                let known = [OTHER_CONTENTS, MORE];
                if !known
                    .into_iter()
                    .any(|table| listed(table, system, address))
                {
                    assert_eq!(ours, theirs, "{system} chip {chip:#X} ${address:X}");
                }
            }
        }
        Err(reason) => println!("{system}: not compared ({reason})"),
    }
}

#[test]
fn own_cores_achievements_suite_game_boy_banks_are_those_of_the_default_core() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    for (system, chip) in [("gb", MBC5), ("gbc", MBC5), ("gb", MMM01)] {
        check(system, chip);
    }
}
