//! States of earlier versions have to stay readable.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{SavedState, StateCodec};

use crate::cartridge::Cartridge;
use crate::console::Console;
use crate::save_state::VERSION;
use crate::sound::{Model, Sound};
use crate::test_programs::{console, state, Random};

/// Header bytes (type, RAM size) of each kind of cartridge, and whether it is for the Color.
const CARTRIDGES: [(&str, u8, u8, bool); 9] = [
    ("Game Boy", 0x00, 0, false),
    ("Color", 0x00, 0, true),
    ("MBC1", 0x03, 3, false),
    ("MBC2", 0x06, 0, false),
    ("MBC3 with clock", 0x10, 3, true),
    ("MBC5", 0x1B, 3, true),
    ("MBC7", 0x22, 0, true),
    ("HuC3", 0xFE, 3, false),
    ("camera", 0xFC, 4, false),
];

/// What each version saves, as one fingerprint per cartridge above. Only add rows: a changed
/// one means that states made by a release can no longer be read. New or changed fields
/// belong behind `since` with a new `VERSION`.
const LAYOUTS: [[u64; CARTRIDGES.len()]; VERSION as usize] = [[
    0xC640DA5747FF08E0,
    0x006826E335CE5348,
    0x50953763C1DA38C0,
    0xAB376475A299078D,
    0x579D7009E9A68681,
    0x9679EF354979CCA8,
    0x82085F5CB2BC1689,
    0xD4E63F78E0974738,
    0xCCE3BF69C44157C5,
]];

fn cartridge(index: usize) -> Console {
    let (_, kind, ram, color) = CARTRIDGES[index];
    console(kind, ram, color, 0x2_0000, &[])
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
        for ((name, ..), (found, known)) in CARTRIDGES.iter().zip(found.iter().zip(known)) {
            assert!(
                found == known,
                "version {} of {name} is not what it was; all are now {layouts:#X?}",
                version + 1
            );
        }
    }
}

#[test]
fn every_cartridge_comes_back_as_it_was() {
    for (index, (name, ..)) in CARTRIDGES.iter().enumerate() {
        let mut console = cartridge(index);
        console.battery_ram().fill(0x3C);
        console.run_frame(0, true);
        // Some bank, with RAM switched on.
        for (address, value) in [(0x0000, 0x0A), (0x2100, 5), (0x4000, 1)] {
            console.bus.write(address, value, console.bus.clock);
        }
        let saved = state(&mut console);
        let banks = (console.bus.read_map, console.bus.write_map);
        let mut other = cartridge(index);
        assert!(other.load_state(&saved), "{name}");
        let again = state(&mut other);
        let differs = saved.iter().zip(&again).position(|(a, b)| a != b);
        assert_eq!(differs, None, "{name}: first different byte");
        assert_eq!((other.bus.read_map, other.bus.write_map), banks, "{name}");
    }
}

#[test]
fn a_state_with_other_battery_ram_still_loads() {
    let mut console = cartridge(2);
    let size = console.battery_ram().len();
    console.battery_ram().fill(7);
    console.work_ram().fill(9);
    let saved = state(&mut console);
    // The same state from a time when the core gave the cartridge twice as much, or half.
    let ram = 16 + console.work_ram().len();
    let mut long = saved.clone();
    long.splice(ram + size..ram + size, vec![1; size]);
    let mut short = saved;
    short.drain(ram + size / 2..ram + size);
    for (mut state, saved) in [(long, size * 2), (short, size / 2)] {
        state[12..16].copy_from_slice(&(saved as u32).to_le_bytes());
        let mut other = cartridge(2);
        other.battery_ram().fill(5);
        assert!(!other.load_state(&state[..state.len() - 1]));
        assert!(other.load_state(&state));
        let kept = saved.min(size);
        assert!(other.battery_ram()[..kept].iter().all(|&byte| byte == 7));
        assert!(other.battery_ram()[kept..].iter().all(|&byte| byte == 5));
        assert!(other.work_ram() == console.work_ram());
        assert!(other.cpu == console.cpu);
    }
}

#[test]
fn states_of_newer_cores_and_of_the_other_console_are_refused() {
    let mut console = cartridge(0);
    let mut saved = state(&mut console);
    assert!(!cartridge(1).load_state(&saved));
    for version in [0, VERSION + 1, u32::MAX] {
        saved[8..12].copy_from_slice(&version.to_le_bytes());
        assert!(!console.load_state(&saved));
    }
}

const ROMS: [(&str, &[u8]); 2] = [
    (
        "gb",
        include_bytes!("../../../test-assets/roms/nostyra-test.gb"),
    ),
    (
        "gbc",
        include_bytes!("../../../test-assets/roms/nostyra-test.gbc"),
    ),
];

fn fixture(version: u32, kind: &str) -> std::path::PathBuf {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/states/nostyra_gb"
    );
    std::path::Path::new(folder).join(format!("v{version}-{kind}.state.gz"))
}

/// Real files, written by each version 100 frames into the project's test ROMs.
#[test]
fn states_written_by_every_version_go_on() {
    for (version, (kind, rom)) in (1..=VERSION).flat_map(|v| ROMS.map(|rom| (v, rom))) {
        let file = std::fs::File::open(fixture(version, kind)).unwrap();
        let mut saved = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut saved).unwrap();
        assert_eq!(saved[8..12], version.to_le_bytes());
        let mut console = Console::new(&Cartridge::parse(rom).unwrap());
        console.battery_ram().fill(0);
        assert!(console.load_state(&saved), "version {version}, {kind}");
        assert_eq!(console.battery_ram()[..2], [0x41, 0xA5]);
        let ram = console.work_ram().to_vec();
        assert!(ram == saved[16..16 + ram.len()]);
        let mut show = |buttons| {
            console.audio().clear();
            for _ in 0..10 {
                console.run_frame(buttons, true);
            }
            let loud = console.audio().iter().any(|s| s.unsigned_abs() > 1000);
            assert!(loud, "version {version}, {kind} lost its tone");
            console.picture().to_vec()
        };
        let first = show(0);
        assert!(first != show(0), "version {version}, {kind} stands still");
        assert!(show(0) != show(0x80), "no reaction to a button");
    }
}

/// Run once for a new version: `cargo test -p nostyra-gb write_state -- --ignored`.
#[test]
#[ignore = "writes the fixtures of the current version"]
fn write_state_of_this_version() {
    for (kind, rom) in ROMS {
        let mut console = Console::new(&Cartridge::parse(rom).unwrap());
        console.battery_ram()[..2].copy_from_slice(&[0x40, 0xA5]);
        for _ in 0..100 {
            console.run_frame(0, true);
        }
        let path = fixture(VERSION, kind);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create_new(path).unwrap();
        let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
        std::io::Write::write_all(&mut file, &state(&mut console)).unwrap();
        file.finish().unwrap();
    }
}

/// Whatever is in a file, the game may go wrong but must not take the program down with it.
#[test]
fn damaged_states_stop_nothing() {
    let mut random = Random(99);
    for round in 0..900 {
        let index = round % CARTRIDGES.len();
        let mut console = cartridge(index);
        console.run_frame(0, true);
        let mut saved = state(&mut console);
        // Behind the memory: some bytes changed, all of them, or all bits set.
        let start = 16 + console.work_ram().len() + console.battery_ram().len();
        for byte in &mut saved[start..] {
            *byte = match round / CARTRIDGES.len() % 3 {
                0 if random.below(12) != 0 => *byte,
                2 => 0xFF,
                _ => random.byte(),
            };
        }
        console.load_state(&saved);
        // The sound has tests of its own.
        console.bus.sound = Sound::new(Model::Color);
        console.bus.sound.repair_times(console.bus.clock);
        for frame in 0..3 {
            // MBC7's EEPROM shifts a bit; speed, scroll and palettes are used.
            for (address, value) in [
                (0x0000, 0x0A),
                (0x4000, 0x40),
                (0xA080, 0x80),
                (0xA080, 0xC0),
                (0xFF43, frame),
                (0xFF69, 1),
                (0xFF04, 0),
            ] {
                console.bus.write(address, value, console.bus.clock);
            }
            console.update_clocks((frame == 1).then_some(1_766_000_000));
            console.run_frame(0xFF * (frame & 1), frame != 1);
            state(&mut console);
        }
    }
}
