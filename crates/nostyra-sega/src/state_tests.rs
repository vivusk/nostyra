//! States of earlier versions have to stay readable.

use nostyra_core_kit::{Content, Input, Machine, Memory, Outputs, SavedState, StateCodec};

use crate::libretro_core::Console;

const VERSION: u32 = Console::VERSION;

/// One of each kind of cartridge that saves something of its own.
const CARTRIDGES: [&str; 9] = [
    "SG-1000",
    "Master System",
    "Master System with FM",
    "Game Gear",
    "Mega Drive",
    "Mega Drive with EEPROM",
    "Mega Drive with J-Cart",
    "Mega Drive with both",
    "Mega Drive with SVP",
];

/// What each version saves, as one fingerprint per cartridge above. Only add rows: a changed
/// one means that states made by a release can no longer be read. New or changed fields
/// belong behind `since` with a new `VERSION`.
const LAYOUTS: [[u64; 9]; VERSION as usize] = [[
    0xD2CBA73711BC50C6,
    0xD2CBA73711BC50C6,
    0x262AF8C416402AB3,
    0xD2CBA73711BC50C6,
    0x4FEAD48C17D28D5B,
    0x886BC4DE97208711,
    0xD95057616AA7FAD6,
    0x14257831CDBCE1B4,
    0x26F0E1FCF92E92DC,
]];

fn load(name: &str, data: &[u8]) -> Console {
    let content = Content {
        data,
        path: Some(name),
    };
    Console::load(&content, &|_| None).unwrap()
}

fn cartridge(index: usize) -> Console {
    let mut rom = vec![0; 0x2_0000];
    let (file, number) = match index {
        0 => ("a.sg", ""),
        1 | 2 => ("a.sms", ""),
        3 => ("a.gg", ""),
        4 => ("a.md", "T-00000"),
        5 => ("a.md", "MK-1215"),
        6 => ("a.md", "T-120066"),
        7 => ("a.md", "T-120096"),
        _ => ("a.md", "MK-1229"),
    };
    rom[0x7FF0..0x7FF8].copy_from_slice(b"TMR SEGA");
    rom[0x7FFF] = if index == 2 { 0x3C } else { 0x4C };
    if index == 8 {
        rom[0x1C8..0x1CA].copy_from_slice(b"SV");
    }
    rom[0x183..][..number.len()].copy_from_slice(number.as_bytes());
    load(file, &rom)
}

#[test]
fn released_state_layouts_never_change() {
    let layouts: Vec<Vec<u64>> = (1..=VERSION)
        .map(|version| {
            let describe = |index| {
                let mut codec = StateCodec::describe(version);
                cartridge(index).sync_state(&mut codec, 0x2000);
                codec.fingerprint()
            };
            (0..CARTRIDGES.len()).map(describe).collect()
        })
        .collect();
    for (version, (found, known)) in layouts.iter().zip(&LAYOUTS).enumerate() {
        for (name, (found, known)) in CARTRIDGES.iter().zip(found.iter().zip(known)) {
            assert!(
                found == known,
                "version {} of {name} is not what it was; all are now {layouts:#X?}",
                version + 1
            );
        }
    }
}

#[test]
fn a_copy_that_goes_on_after_the_frame_survives_loading() {
    let program: [u16; 22] = [
        // Reset the FM chip and set registers 1, 12, 15 and 19 to 23.
        0x33FC, 0x0100, 0x00A1, 0x1200, 0x41F9, 0x00C0, 0x0004, 0x30BC, 0x8154, 0x20BC, 0x8C81,
        0x8F02, 0x20BC, 0x93FF, 0x94FF, 0x20BC, 0x9500, 0x9600, 0x30BC, 0x9700, 0x4E71, 0x4E71,
    ];
    // Copy 64 Ki words for ever.
    let again: [u16; 4] = [0x20BC, 0x4000, 0x0080, 0x60F8];
    let mut rom = vec![0; 0x2_0000];
    rom[1] = 0xFF;
    rom[6] = 2;
    for (at, word) in program.iter().chain(&again).enumerate() {
        rom[0x200 + at * 2..][..2].copy_from_slice(&word.to_be_bytes());
    }
    let state = |console: &mut Console| {
        let mut state = vec![0; console.state_size()];
        assert!(console.save_state(&mut state));
        state
    };
    let (mut first, mut second) = (load("a.md", &rom), load("a.md", &rom));
    for frame in 0..40 {
        first.step(&Input::NONE, ALL);
        second.step(&Input::NONE, ALL);
        let saved = state(&mut first);
        assert!(state(&mut second) == saved, "frame {frame}");
        assert!(second.load_state(&saved));
        assert!(state(&mut second) == saved, "loaded after frame {frame}");
    }
}

const ROMS: [(&str, &[u8]); 4] = [
    (
        "a.gen",
        include_bytes!("../../../test-assets/roms/nostyra-test.gen"),
    ),
    (
        "a.sms",
        include_bytes!("../../../test-assets/roms/nostyra-test.sms"),
    ),
    (
        "a.gg",
        include_bytes!("../../../test-assets/roms/nostyra-test.gg"),
    ),
    (
        "a.sg",
        include_bytes!("../../../test-assets/roms/nostyra-test.sg"),
    ),
];
const ALL: Outputs = Outputs {
    video: true,
    audio: true,
};

fn fixture(version: u32, name: &str) -> std::path::PathBuf {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/states/nostyra_sega"
    );
    let system = name.trim_start_matches("a.");
    std::path::Path::new(folder).join(format!("{system}-v{version}.state.gz"))
}

/// Real files, one written by each version and system: 100 frames into the project's test
/// ROMs. They go on like a console that never stopped.
#[test]
fn states_written_by_every_version_go_on() {
    for (name, rom) in ROMS {
        for version in 1..=VERSION {
            let file = std::fs::File::open(fixture(version, name)).unwrap();
            let mut state = Vec::new();
            let mut file = flate2::read::GzDecoder::new(file);
            std::io::Read::read_to_end(&mut file, &mut state).unwrap();
            assert_eq!(state[8..12], version.to_le_bytes());
            let mut console = load(name, rom);
            assert!(console.load_state(&state), "version {version} of {name}");
            let mut other = load(name, rom);
            for _ in 0..100 {
                other.step(&Input::NONE, ALL);
            }
            assert!(console.memory(Memory::Work) == other.memory(Memory::Work));
            for frame in 0..60 {
                let mut input = Input::NONE;
                input.pads[0] = if frame > 30 { 0x10 } else { 0 };
                console.audio().clear();
                console.step(&input, ALL);
                other.step(&input, ALL);
                assert!(
                    console.picture().pixels == other.picture().pixels,
                    "version {version} of {name}, frame {frame}"
                );
            }
            assert!(console.audio().iter().any(|sample| *sample != 0), "{name}");
        }
    }
}

/// Run once for a new version: `cargo test -p nostyra-sega write_states -- --ignored`.
#[test]
#[ignore = "writes the fixtures of the current version"]
fn write_states_of_this_version() {
    for (name, rom) in ROMS {
        let mut console = load(name, rom);
        for _ in 0..100 {
            console.step(&Input::NONE, ALL);
        }
        let mut state = vec![0; console.state_size()];
        assert!(console.save_state(&mut state));
        let path = fixture(VERSION, name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create_new(path).unwrap();
        let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
        std::io::Write::write_all(&mut file, &state).unwrap();
        file.finish().unwrap();
    }
}
