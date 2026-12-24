//! States of earlier versions have to stay readable.

use std::path::{Path, PathBuf};

use nostyra_core_kit::{Content, Input, Machine, Memory, Outputs, SavedState, StateCodec};
use nostyra_cpu_6502::Cpu;

use crate::fuzz_tests::{cartridge, state, ALL_CARTS};
use crate::libretro_core::Console;
use crate::save_state::VERSION;

/// What each version saves, as one fingerprint per cartridge of the list. Only add rows and,
/// for new kinds, columns: a changed one means that states made by a release can no longer be
/// read. New or changed fields belong behind `since` with a new `VERSION`.
const LAYOUTS: [[u64; ALL_CARTS]; VERSION as usize] = [[
    0x9110B025AAF4AFA6,
    0x9110B025AAF4AFA6,
    0x76F90CDACFA4DD26,
    0x10BED8849472B872,
    0x9110B025AAF4AFA6,
    0x76F90CDACFA4DD26,
    0x9110B025AAF4AFA6,
    0x76F90CDACFA4DD26,
    0x9110B025AAF4AFA6,
    0x76F90CDACFA4DD26,
    0x8C63C1B8E62D2C93,
    0x9110B025AAF4AFA6,
    0x19FB828BB2EAFAAE,
    0x9110B025AAF4AFA6,
    0x9110B025AAF4AFA6,
    0x5EE7D06F0F160C26,
    0x39F05932EEDE9EFA,
    0x9110B025AAF4AFA6,
    0x9110B025AAF4AFA6,
    0xCC7AF1B835381666,
    0x9110B025AAF4AFA6,
    0x9110B025AAF4AFA6,
    0x76F90CDACFA4DD26,
    0x9110B025AAF4AFA6,
    0x76F90CDACFA4DD26,
    0x9110B025AAF4AFA6,
    0x76F90CDACFA4DD26,
    0x9110B025AAF4AFA6,
    // The 7800's.
    0x1F2699E2DF84163E,
    0x1F2699E2DF84163E,
    0x5228A682EBE1D2CD,
    0x20402CBE0A6AD98D,
    0x1F2699E2DF84163E,
    0x5228A682EBE1D2CD,
    0x9B3D51C25B2EE1FE,
    0x1F2699E2DF84163E,
    0x5228A682EBE1D2CD,
    0xDD6AADFDC38BDACD,
    0xC61F882A8D062ADE,
    0x1F2699E2DF84163E,
    0x1F2699E2DF84163E,
]];

#[test]
fn released_state_layouts_never_change() {
    let layouts: Vec<Vec<u64>> = (1..=VERSION)
        .map(|version| {
            let describe = |index| {
                let mut codec = StateCodec::describe(version);
                cartridge(index).sync_state(&mut codec, 0);
                codec.fingerprint()
            };
            (0..ALL_CARTS).map(describe).collect()
        })
        .collect();
    assert!(
        layouts
            .iter()
            .zip(&LAYOUTS)
            .all(|(found, known)| found == known),
        "a released layout is not what it was; all are now {layouts:#X?}"
    );
}

const ROM_2600: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.a26");
const ROM_7800: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.a78");
/// With the name of the file that holds each one's state.
const ROMS: [(&str, &[u8]); 2] = [("2600", ROM_2600), ("7800", ROM_7800)];

fn fixture(version: u32, console: &str) -> PathBuf {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/states/nostyra_atari"
    );
    Path::new(folder).join(format!("v{version}-{console}.state.gz"))
}

fn test_rom(rom: &[u8]) -> Console {
    let content = Content {
        data: rom,
        path: None,
    };
    Console::load(&content, &|_| None).unwrap()
}

/// Holds a button for some frames. Returns the picture and the RAM.
fn play(console: &mut Console, frames: usize, button: u16) -> (Vec<u32>, Vec<u8>) {
    let mut input = Input::NONE;
    input.pads[0] = button;
    let outputs = Outputs {
        video: true,
        audio: true,
    };
    for _ in 0..frames {
        console.audio().clear();
        console.step(&input, outputs);
    }
    let picture = console.picture().pixels.to_vec();
    (picture, console.memory(Memory::Work).to_vec())
}

/// Real files, written by each version 100 frames into the project's test ROMs: going on
/// from there has to be the same as never having stopped.
#[test]
fn states_written_by_every_version_go_on() {
    for (name, rom) in ROMS {
        for version in 1..=VERSION {
            let file = std::fs::File::open(fixture(version, name)).unwrap();
            let mut saved = Vec::new();
            std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut saved)
                .unwrap();
            assert_eq!(saved[8..12], version.to_le_bytes());
            let mut loaded = test_rom(rom);
            assert!(loaded.load_state(&saved), "{name}, version {version}");
            let mut played = test_rom(rom);
            let early = play(&mut played, 20, 0);
            assert!(early != play(&mut played, 80, 0), "{name} stands still");
            for button in [0, 1, 1 << 4] {
                let went_on = play(&mut loaded, 20, button);
                assert!(
                    went_on == play(&mut played, 20, button),
                    "{name}, version {version}"
                );
            }
        }
    }
}

/// Run once for a new version: `cargo test -p nostyra-atari write_states -- --ignored`.
#[test]
#[ignore = "writes the fixtures of the current version"]
fn write_states_of_this_version() {
    for (name, rom) in ROMS {
        let mut console = test_rom(rom);
        play(&mut console, 100, 0);
        let path = fixture(VERSION, name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create_new(path).unwrap();
        let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
        std::io::Write::write_all(&mut file, &state(&mut console)).unwrap();
        file.finish().unwrap();
    }
}

fn cpu(console: &mut Console) -> &mut Cpu {
    match console {
        Console::Atari2600(console, _) => &mut console.cpu,
        Console::Atari7800(console) => &mut console.cpu,
    }
}

/// A program that halts the processor in its first frame. On the 7800 an interrupt comes in
/// every line of the picture; its handler, like the program after the halt, counts in RAM.
fn halting_program(is_7800: bool) -> (Vec<u8>, usize) {
    let code: &[u8] = &[
        0xA9, 0x18, 0x85, 0x2C, // 0xF000: lda #0x18, sta DPPH
        0xA9, 0x00, 0x85, 0x30, // lda #0, sta DPPL
        0xA9, 0x80, 0x8D, 0x00, 0x18, // lda #0x80, sta 0x1800: one line and an interrupt
        0xA9, 0x40, 0x85, 0x3C, // lda #0x40, sta CTRL
        0x38, // sec
        0x02, // the halt
        0xE6, 0x90, // 0xF013: inc 0x90
        0x4C, 0x13, 0xF0, // jmp 0xF013
    ];
    let mut rom = vec![0; if is_7800 { 0xC000 } else { 0x1000 }];
    let start = rom.len() - 0x1000;
    rom[start..][..code.len()].copy_from_slice(code);
    let end = rom.len();
    let signature = if is_7800 { [0xFF, 0x47] } else { [0; 2] };
    rom[end - 8..end - 6].copy_from_slice(&signature);
    rom[end - 6..].copy_from_slice(&[0x13, 0xF0, 0, 0xF0, 0x13, 0xF0]);
    (rom, if is_7800 { 0x2090 } else { 0x10 })
}

#[test]
fn a_stopped_processor_stays_stopped_after_loading() {
    for is_7800 in [false, true] {
        let (rom, counter) = halting_program(is_7800);
        let mut console = test_rom(&rom);
        assert_eq!(matches!(console, Console::Atari7800(_)), is_7800);
        play(&mut console, 3, 0);
        let stopped = *cpu(&mut console);
        // With the carry that the program has set.
        assert_eq!(stopped.carry, 0x81);
        let saved = state(&mut console);

        // Loaded where the processor never stopped.
        let mut loaded = test_rom(&rom);
        cpu(&mut loaded).pc = 0xF013;
        play(&mut loaded, 1, 0);
        assert!(loaded.load_state(&saved));
        assert_eq!(cpu(&mut loaded).carry, 0x81);
        assert!(state(&mut loaded) == saved);
        assert!(play(&mut loaded, 5, 0) == play(&mut console, 5, 0));
        assert_eq!(play(&mut loaded, 1, 0).1[counter], 0);
        assert_eq!(cpu(&mut loaded).pc, stopped.pc);

        // The reset line gets it going, but only up to the same place. A state from before
        // the halt does as well.
        let before = state(&mut test_rom(&rom));
        assert!(loaded.load_state(&before));
        assert_eq!(cpu(&mut loaded).carry & 0x80, 0);
        console.reset();
        assert_eq!(cpu(&mut console).carry & 0x80, 0);
        assert_eq!(cpu(&mut console).pc, 0xF000);
    }
}
