//! Loading a state keeps every value that a running console can have, and brings what a
//! damaged file holds into range.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{Machine, Memory, SavedState};

use crate::cart2600::Scheme;
use crate::fuzz_tests::state;
use crate::libretro_core::Console;
use crate::test_programs::{atari_2600, console_2600, load, play, rom_2600, rom_7800};
use crate::tia::LINE;

/// Loads the console's state into a new one, which has to hold the same then.
fn comes_back(console: &mut Console, new: &dyn Fn() -> Console) -> bool {
    let saved = state(console);
    let mut loaded = new();
    assert!(loaded.load_state(&saved));
    state(&mut loaded) == saved
}

/// Pitfall II's cartridge with this code at $F100 of both banks.
fn dpc(code: &[u8]) -> Console {
    let mut rom = vec![0xEA; 0x2800];
    for bank in [0, 0x1000] {
        rom[bank + 0x100..][..code.len()].copy_from_slice(code);
        rom[bank + 0xFFA..][..6].copy_from_slice(&[0, 0xF1, 0, 0xF1, 0, 0xF1]);
    }
    console_2600(&rom, Scheme::Dpc)
}

#[test]
fn music_that_the_program_leaves_alone_comes_back() {
    let new = || {
        dpc(&[
            0xA9, 0xFF, 0x8D, 0x45, 0x10, // lda #0xFF, sta 0x1045: fetcher 5 counts from 255
            0xA9, 0x10, 0x8D, 0x5D, 0x10, // lda #0x10, sta 0x105D: with the oscillator
            0x4C, 0x0A, 0xF1, // 0xF10A: jmp 0xF10A
        ])
    };
    let mut console = new();
    for frame in 0..30 {
        play(&mut console, 1);
        assert!(comes_back(&mut console, &new), "frame {frame}");
    }
    // It went on all the time: 30 frames of 320 lines, at 20 kHz.
    let dpc = atari_2600(&mut console).bus.cart.dpc.as_ref().unwrap();
    let ticks = 30 * 320 * 76 * 20_000 / 1_193_182;
    assert_eq!(i64::from(dpc.fetchers[5].counter), -ticks & 0xFF);
}

/// A program that runs into the chip's registers makes it read, but at no known time. The
/// last one of the frame before is none.
#[test]
fn music_does_not_run_ahead_when_its_registers_are_fetched() {
    let mut console = dpc(&[]);
    let chip = atari_2600(&mut console).bus.cart.dpc.as_mut().unwrap();
    chip.now = 15_000;
    chip.finish_frame(20_000);
    chip.touch(4, None);
    assert_eq!(chip.clock, 0);
}

#[test]
fn damaged_fetchers_stay_within_the_graphics() {
    let mut console = dpc(&[
        0xAD, 0x08, 0x10, // 0xF100: lda 0x1008, which reads with fetcher 0
        0xAD, 0x0D, 0x10, // lda 0x100D
        0x4C, 0x00, 0xF1, // jmp 0xF100
    ]);
    play(&mut console, 2);
    let good = state(&mut console);
    for at in 16..good.len() {
        let mut bad = good.clone();
        bad[at] = 0xFF;
        console.load_state(&bad);
        play(&mut console, 2);
    }
}

#[test]
fn a_timer_that_is_long_over_comes_back() {
    // lda #5, sta TIM8T, 0xF005: jmp 0xF005
    let rom = rom_7800(&[0xA9, 5, 0x8D, 0x95, 2, 0x4C, 5, 0xF0], &[0x40]);
    for name in ["x.a78", "x (Europe).a78"] {
        let new = || load(&rom, name).unwrap();
        let mut console = new();
        for frame in 0..100 {
            play(&mut console, 1);
            assert!(comes_back(&mut console, &new), "{name}, frame {frame}");
        }
    }
}

/// The next bank after the highest number that a damaged state may hold is one, too.
#[test]
fn damaged_banks_are_brought_into_range() {
    // 0xF000: bit 0xFFF0, jmp 0xF000. Each read brings the next bank.
    let bank = rom_2600(&[0x2C, 0xF0, 0xFF, 0x4C, 0, 0xF0]);
    let new = || console_2600(&bank.repeat(16), Scheme::Megaboy);
    let mut console = new();
    atari_2600(&mut console).bus.cart.banks = [u16::MAX; 4];
    let saved = state(&mut console);
    let mut loaded = new();
    assert!(loaded.load_state(&saved));
    play(&mut loaded, 1);
}

/// A copy of a player that changes its width on the way is ahead by up to 23 of its bits.
#[test]
fn a_copy_that_changes_its_width_comes_back() {
    let new = || console_2600(&rom_2600(&[0x4C, 0, 0xF0]), Scheme::Plain);
    let mut furthest = 0;
    for start in 0..76 {
        let mut console = new();
        play(&mut console, 1);
        let tia = &mut atari_2600(&mut console).bus.tia;
        tia.write(0x1B, 0xFF, 0); // GRP0
        tia.write(0x04, 7, 3); // NUSIZ0: four times as wide
        tia.write(0x10, 0, (22 + start / 2) * 3 + 90); // RESP0
        tia.write(0x04, 7, LINE);
        tia.write(0x04, 0, LINE + 225); // as wide as usual, near the end of the next line
        tia.finish_frame(2 * LINE);
        furthest = furthest.min(tia.objects[0].place.skew);
        assert!(comes_back(&mut console, &new), "RESP0 at {start}");
    }
    assert!(furthest < -8, "{furthest}");
}

/// The last instruction of a frame can end in the next one.
#[test]
fn capacitors_that_have_just_begun_to_fill_come_back() {
    let new = || console_2600(&rom_2600(&[0x4C, 0, 0xF0]), Scheme::Plain);
    let mut console = new();
    play(&mut console, 1);
    atari_2600(&mut console).bus.controls.filling_since = 5;
    assert!(comes_back(&mut console, &new));
}

/// Achievements look at memory between loading and the next frame.
#[test]
fn the_view_of_memory_is_up_to_date_after_loading() {
    // 0xF000: inc 0x90, jmp 0xF000
    let rom = rom_7800(&[0xE6, 0x90, 0x4C, 0, 0xF0], &[0x40]);
    let mut console = load(&rom, "x.a78").unwrap();
    play(&mut console, 3);
    let saved = state(&mut console);
    let view = console.memory(Memory::Work).to_vec();
    play(&mut console, 1);
    assert!(console.memory(Memory::Work) != view);
    assert!(console.load_state(&saved));
    assert!(console.memory(Memory::Work) == view);
}
