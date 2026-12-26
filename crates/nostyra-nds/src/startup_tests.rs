//! Files that are no game, or not whole, are refused with a message.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{Input, Machine, Outputs};

use crate::console::{Console, ARM7, ARM9};
use crate::interrupts::line;
use crate::startup::checksum;
use crate::state_tests::run;

const DRAW: Outputs = Outputs {
    video: true,
    audio: true,
};

/// What a menu does that folds the console.
fn fold(console: &mut Console, is_closed: bool) {
    console.options_changed(&|name| {
        let is_lid = name == c"nostyra_nds_lid";
        is_lid.then(|| if is_closed { "closed" } else { "open" }.to_owned())
    });
}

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
    let hold = |console: &mut Console, is_closed| {
        fold(console, is_closed);
        console.step(&Input::NONE, DRAW);
        let folded = console.read_io(ARM7, 0x0400_0134, 0) >> 23 & 1;
        let interrupts = &mut console.cores[ARM7].interrupts.requests;
        (folded, std::mem::take(interrupts) & line::HINGE)
    };
    assert_eq!(hold(&mut console, false), (0, 0));
    assert_eq!(hold(&mut console, true), (1, 0));
    assert_eq!(hold(&mut console, true), (1, 0));
    assert_eq!(hold(&mut console, false), (0, line::HINGE));
    assert_eq!(hold(&mut console, false), (0, 0));
}

/// The app rewinds with L2.
#[test]
fn no_button_folds_the_console() {
    let mut console = Console::start(&cartridge()).unwrap();
    let mut input = Input::NONE;
    input.pads[0] = !0;
    console.step(&input, DRAW);
    assert_eq!(console.read_io(ARM7, 0x0400_0134, 0) >> 23 & 1, 0);
}

#[test]
fn a_sleeping_console_stands_still() {
    let mut console = Console::start(&cartridge()).unwrap();
    let mut hold = |is_closed| {
        fold(&mut console, is_closed);
        console.step(&Input::NONE, DRAW);
        if is_closed && !console.kept.asleep {
            console.cores[ARM7].interrupts.enabled = line::HINGE;
            console.sleep();
        }
        (console.cores[ARM9].clock, console.audio.len())
    };
    let (asleep_since, _) = hold(true);
    assert_eq!(hold(true), (asleep_since, 2 * 547));
    assert_eq!(hold(true), (asleep_since, 2 * 547));
    assert!(hold(false).0 > asleep_since);
    // Too late: it has been unfolded already.
    console.cores[ARM7].interrupts.requests = 0;
    console.sleep();
    assert!(console.kept.asleep);
    run(&mut console, 1, true);
    assert!(!console.kept.asleep);
}

#[test]
fn endless_transfers_do_not_hang() {
    const ON: u32 = 1 << 31 | 1 << 26;
    let mut console = Console::start(&cartridge()).unwrap();
    // For the geometry engine, for ever, but to somewhere else.
    let base = [0x0200_4000, 0x0200_8000, ON | 7 << 27 | 1 << 25];
    for (i, value) in base.into_iter().enumerate() {
        console.write_dma(ARM9, 4 * i as u32, value, u32::MAX, 0);
    }
    run(&mut console, 3, false);
    // Two that start each other.
    for at in 0..16 {
        let value = if at & 1 == 0 { 0 } else { ON | 2 << 21 | 8 };
        console.memory.set(0x4000 + 4 * at, value.to_le_bytes());
    }
    let now = console.cores[ARM9].clock;
    for (offset, value) in [
        (0, 0x0200_4000),
        (4, 0x0400_00C4),
        (12, 0x0200_4000),
        (16, 0x0400_00B8),
        (8, 0),
        (8, ON | 2 << 21 | 8),
    ] {
        console.write_dma(ARM9, offset, value, u32::MAX, now);
    }
    run(&mut console, 3, false);
}
