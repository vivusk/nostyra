//! Files that are no game, or not whole, are refused with a message.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{Input, Machine, Outputs};

use crate::console::{Console, ARM7, ARM9};
use crate::interrupts::line;
use crate::startup::checksum;
use crate::state_tests::run;

/// The button that folds the console.
const FOLD: u16 = 1 << 12;

fn refusal(rom: &[u8]) -> String {
    Console::start(rom).err().unwrap_or_default()
}

/// A file whose ARM9 program begins in the secure area.
fn cartridge() -> Vec<u8> {
    let mut rom = vec![0; 0x9000];
    for (at, offset, address) in [
        (0x20, 0x4000u32, 0x0200_0000u32),
        (0x30, 0x8000, 0x037F_8000),
    ] {
        let words = [offset, address, address, 0x800];
        for (i, word) in words.into_iter().enumerate() {
            rom[at + 4 * i..at + 4 * i + 4].copy_from_slice(&word.to_le_bytes());
        }
    }
    for (i, byte) in rom[0x4000..0x8000].iter_mut().enumerate() {
        *byte = ((i * 7) >> 3) as u8;
    }
    rom
}

#[test]
fn files_without_a_game_are_refused() {
    for rom in [&[][..], &[0; 0x200], &[0xFF; 0x1000], b"PK\x03\x04"] {
        assert!(!refusal(rom).is_empty());
    }
    let rom = cartridge();
    assert!(refusal(&rom[..0x8400]).contains("damaged"));
}

#[test]
fn encrypted_files_are_refused() {
    let mut rom = cartridge();
    assert_eq!(refusal(&rom), "");
    let sum = checksum(0xFFFF, &rom[0x4000..0x8000]);
    rom[0x6C..0x6E].copy_from_slice(&sum.to_le_bytes());
    assert!(refusal(&rom).contains("encrypted"));
    // Decrypted, the checksum no longer fits.
    rom[0x4000..0x4008].copy_from_slice(&[0xFF, 0xDE, 0xFF, 0xE7, 0xFF, 0xDE, 0xFF, 0xE7]);
    assert_eq!(refusal(&rom), "");
}

#[test]
fn unfolding_wakes_the_console_up() {
    let mut console = Console::start(&cartridge()).unwrap();
    let hold = |console: &mut Console, buttons| {
        let mut input = Input::NONE;
        input.pads[0] = buttons;
        console.step(
            &input,
            Outputs {
                video: true,
                audio: true,
            },
        );
        let folded = console.read_io(ARM7, 0x0400_0134, 0) >> 23 & 1;
        let interrupts = &mut console.cores[ARM7].interrupts.requests;
        (folded, std::mem::take(interrupts) & line::HINGE)
    };
    assert_eq!(hold(&mut console, 0), (0, 0));
    assert_eq!(hold(&mut console, FOLD), (1, 0));
    assert_eq!(hold(&mut console, FOLD), (1, 0));
    assert_eq!(hold(&mut console, 0), (0, line::HINGE));
    assert_eq!(hold(&mut console, 0), (0, 0));
}

#[test]
fn a_sleeping_console_stands_still() {
    let mut console = Console::start(&cartridge()).unwrap();
    let mut hold = |buttons| {
        let mut input = Input::NONE;
        input.pads[0] = buttons;
        console.step(
            &input,
            Outputs {
                video: true,
                audio: true,
            },
        );
        if buttons == FOLD && !console.kept.asleep {
            console.cores[ARM7].interrupts.enabled = line::HINGE;
            console.sleep();
        }
        (console.cores[ARM9].clock, console.audio.len())
    };
    let (asleep_since, _) = hold(FOLD);
    assert_eq!(hold(FOLD), (asleep_since, 2 * 547));
    assert_eq!(hold(FOLD), (asleep_since, 2 * 547));
    assert!(hold(0).0 > asleep_since);
    // Too late: it has been unfolded already.
    console.cores[ARM7].interrupts.requests = 0;
    console.sleep();
    assert!(console.kept.asleep);
    run(&mut console, 1, true);
    assert!(!console.kept.asleep);
}
