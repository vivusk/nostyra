//! Sound while states are loaded, as run-ahead, rewinding and online play do it.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use crate::fuzz_tests::state;
use crate::test_programs::{load, rom_2600, rom_7800, ALL};

/// What happens between two frames that one hears.
#[derive(Clone, Copy, PartialEq)]
enum Between {
    Nothing,
    SaveAndLoad,
    /// A frame in silence, then back.
    RunAhead,
}

fn sound(rom: &[u8], name: &str, between: Between) -> Vec<i16> {
    let mut console = load(rom, name).unwrap();
    let mut sound = Vec::new();
    for _ in 0..60 {
        console.audio().clear();
        console.step(&Input::NONE, ALL);
        sound.extend_from_slice(console.audio());
        if between == Between::Nothing {
            continue;
        }
        let saved = state(&mut console);
        if between == Between::RunAhead {
            let silent = Outputs {
                video: true,
                audio: false,
            };
            console.step(&Input::NONE, silent);
        }
        assert!(console.load_state(&saved));
    }
    sound
}

/// For a cartridge with POKEY at $450.
fn with_pokey(code: &[u8]) -> Vec<u8> {
    let mut rom = vec![0; 128];
    rom[1..10].copy_from_slice(b"ATARI7800");
    rom[49..53].copy_from_slice(&0xC000u32.to_be_bytes());
    rom[54] = 1 << 6;
    rom.extend(rom_7800(code, &[0x40]));
    rom
}

/// A level that changes in silence is there as soon as one listens again.
#[test]
fn nothing_is_missed_in_silence() {
    // Without a tone the level just stays.
    let tia = rom_7800(&[0xA9, 15, 0x85, 0x19, 0x4C, 4, 0xF0], &[0x40]); // lda #15, sta AUDV0
                                                                         // Nor does anything else happen in POKEY before a program sets SKCTL.
    let pokey = with_pokey(&[
        0xA9, 0x1F, 0x8D, 0x51, 4, // lda #0x1F, sta AUDC1
        0x4C, 5, 0xF0, // 0xF005: jmp 0xF005
    ]);
    for rom in [tia, pokey] {
        let mut console = load(&rom, "x.a78").unwrap();
        let silent = Outputs {
            video: true,
            audio: false,
        };
        for _ in 0..10 {
            console.step(&Input::NONE, silent);
        }
        assert!(console.audio().is_empty());
        console.step(&Input::NONE, ALL);
        assert!(console.audio().iter().any(|&sample| sample > 1000));
    }
}

#[test]
fn loading_states_leaves_the_sound_alone() {
    // A tone: AUDC0 = 4, AUDF0 = 15, AUDV0 = 15, and then nothing more.
    let tone = [
        0xA9, 4, 0x85, 0x15, 0xA9, 15, 0x85, 0x17, 0xA9, 15, 0x85, 0x19, 0x4C, 0x0C, 0xF0,
    ];
    // The same with the sound chip that cartridges can have.
    let pokey = with_pokey(&[
        0xA9, 3, 0x8D, 0x5F, 4, // lda #3, sta SKCTL
        0xA9, 40, 0x8D, 0x50, 4, // lda #40, sta AUDF1
        0xA9, 0xAF, 0x8D, 0x51, 4, // lda #0xAF, sta AUDC1
        0x4C, 0x0F, 0xF0, // 0xF00F: jmp 0xF00F
    ]);
    for (rom, name) in [
        (rom_2600(&tone), "x.a26"),
        (rom_7800(&tone, &[0x40]), "x.a78"),
        (pokey, "pokey.a78"),
    ] {
        let plain = sound(&rom, name, Between::Nothing);
        assert!(plain.iter().any(|&sample| sample > 1000), "{name}");
        for between in [Between::SaveAndLoad, Between::RunAhead] {
            assert!(sound(&rom, name, between) == plain, "{name}");
        }
    }
}
