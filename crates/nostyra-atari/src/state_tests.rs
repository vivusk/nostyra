//! States of earlier versions have to stay readable.

use std::path::{Path, PathBuf};

use nostyra_core_kit::{Content, Input, Machine, Memory, Outputs, SavedState, StateCodec};

use crate::fuzz_tests::{cartridge, state, ALL_CARTS};
use crate::libretro_core::Console;
use crate::save_state::VERSION;

/// What each version saves, as one fingerprint per cartridge of the list. Only add rows and,
/// for new kinds, columns: a changed one means that states made by a release can no longer be
/// read. New or changed fields belong behind `since` with a new `VERSION`.
const LAYOUTS: [[u64; ALL_CARTS]; VERSION as usize] = [[
    0xDBC3F375BBD25182,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xC05902334A6BC11E,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xE8435A250E80ADDF,
    0xDBC3F375BBD25182,
    0xB3F934B5EDD3DFA,
    0xDBC3F375BBD25182,
    0xDBC3F375BBD25182,
    0xDECD32C57B0F502,
    0x3E6C1CFED86AFDB6,
    0xDBC3F375BBD25182,
    0xDBC3F375BBD25182,
    0x3FEB6F63C6FE2CC2,
    0xDBC3F375BBD25182,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xDBC3F375BBD25182,
    // The 7800's.
    0x4BB54E4EE00E636,
    0x4BB54E4EE00E636,
    0x81895A05E5FB8DC5,
    0x336A0051DF530585,
    0x4BB54E4EE00E636,
    0x81895A05E5FB8DC5,
    0xE92D7B546D5218F6,
    0x4BB54E4EE00E636,
    0x81895A05E5FB8DC5,
    0x59294074CC4125C5,
    0x23B78DD157E349D6,
    0x4BB54E4EE00E636,
    0x4BB54E4EE00E636,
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
