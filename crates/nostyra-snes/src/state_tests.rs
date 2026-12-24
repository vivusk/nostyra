//! States of earlier versions have to stay readable.

use crate::cartridge::Cartridge;
use crate::chips::tests::console;
use crate::console::Console;
use crate::save_state::VERSION;
use nostyra_core_kit::{SavedState, StateCodec};

/// Header bytes (map mode, type, maker) of each kind of cartridge.
const CARTRIDGES: [(&str, u8, u8, u8); 16] = [
    ("none", 0x20, 0x02, 1),
    ("DSP-1", 0x20, 0x03, 1),
    ("DSP-2", 0x20, 0x05, 1),
    ("DSP-3", 0x30, 0x05, 0xB2),
    ("DSP-4", 0x30, 0x03, 1),
    ("SuperFX", 0x20, 0x15, 1),
    ("OBC1", 0x30, 0x25, 1),
    ("SA-1", 0x23, 0x35, 1),
    ("S-DD1", 0x32, 0x45, 1),
    ("S-RTC", 0x35, 0x55, 1),
    ("SPC7110", 0x3A, 0xF5, 1),
    ("SPC7110 with clock", 0x3A, 0xF9, 1),
    ("CX4", 0x20, 0xF3, 1),
    ("ST010", 0x30, 0xF6, 1),
    ("ST011", 0x30, 0xF6, 1),
    ("ST018", 0x30, 0xF5, 1),
];

/// What each version saves, as one fingerprint per cartridge above. Only add rows: a changed
/// one means that states made by a release can no longer be read. New or changed fields
/// belong behind `since` with a new `VERSION`.
const LAYOUTS: [[u64; 16]; VERSION as usize] = [
    [
        0xE2EC9C12CD35BD5C,
        0x2145B82FE998AFB4,
        0xD24639CA05ECE977,
        0x6CC1D4F419CB3380,
        0xD94FCDE47D06FA03,
        0x9EC950AEA2A239BC,
        0xE2EC9C12CD35BD5C,
        0x40E7D6B6C50B0897,
        0xDFAEA26AB43C47C9,
        0x46DC41485D52D966,
        0x8E418FF632E071CC,
        0xD85AE5B715E55B5D,
        0x32DFD07250F40AAE,
        0xF4C38E626773764C,
        0xC99D8EB2E1EAB269,
        0x64A9103D7B5924B9,
    ],
    [
        0x24F3044977C85C55,
        0x88BF638B31675FD7,
        0xDF65249C237C1402,
        0xECB8055FB22C1069,
        0x2B5455C1C7AB98D8,
        0xDF4B548A4FD7D2ED,
        0x24F3044977C85C55,
        0x12655BAA38A9AD08,
        0x2CB779DE354B48BA,
        0x7F3D2DEC770DBE19,
        0xC585C623B59F4115,
        0x760AAB0465B8B784,
        0xCA9D3B9A68904AD7,
        0x60C6F14B9EB1FE5,
        0xB277543BED9704BE,
        0xFF87C52CFE4A0F3A,
    ],
];

fn cartridge(index: usize) -> Console {
    let (name, map, kind, maker) = CARTRIDGES[index];
    let size = match name {
        "S-RTC" => 5 << 20,
        "ST011" => 1 << 19,
        _ => 1 << 20,
    };
    console(map, kind, maker, size, |_| 0)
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
fn a_state_with_other_battery_ram_still_loads() {
    let mut console = cartridge(0);
    let size = console.map.sram_size;
    console.battery_ram().fill(7);
    console.work_ram().fill(9);
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    // The same state from a time when the core gave the cartridge twice as much, or half.
    let ram = 16 + 0x2_0000;
    let mut long = state.clone();
    long.splice(ram + size..ram + size, vec![1; size]);
    let mut short = state.clone();
    short.drain(ram + size / 2..ram + size);
    for (state, saved) in [(long, size * 2), (short, size / 2)] {
        let mut state = state;
        state[12..16].copy_from_slice(&(saved as u32).to_le_bytes());
        let mut other = cartridge(0);
        other.battery_ram().fill(5);
        assert!(!other.load_state(&state[..state.len() - 1]));
        assert!(other.load_state(&state));
        let kept = saved.min(size);
        assert!(other.battery_ram()[..kept].iter().all(|&byte| byte == 7));
        assert!(other.battery_ram()[kept..].iter().all(|&byte| byte == 5));
        assert!(other.work_ram() == console.work_ram());
        assert_eq!(other.cpu, console.cpu);
    }
}

#[test]
fn a_state_of_a_newer_core_is_refused() {
    let mut console = cartridge(0);
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    for version in [0, VERSION + 1, u32::MAX] {
        state[8..12].copy_from_slice(&version.to_le_bytes());
        assert!(!console.load_state(&state));
    }
}

const ROM: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.sfc");

fn fixture(version: u32) -> std::path::PathBuf {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/states/nostyra_snes"
    );
    std::path::Path::new(folder).join(format!("v{version}.state.gz"))
}

fn test_rom() -> Console {
    Console::new(&Cartridge::parse(ROM, |_| None).unwrap())
}

/// Real files, one written by each version: 100 frames into the project's test ROM.
#[test]
fn states_written_by_every_version_go_on() {
    for version in 1..=VERSION {
        let file = std::fs::File::open(fixture(version)).unwrap();
        let mut state = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut state).unwrap();
        assert_eq!(state[8..12], version.to_le_bytes());
        let mut console = test_rom();
        console.battery_ram().fill(0);
        console.bus.io.tap_auto = 7;
        assert!(console.load_state(&state), "version {version}");
        assert_eq!(console.bus.io.tap_auto, 0, "came with version 2");
        assert_eq!(console.battery_ram()[0], 0x41, "version {version}");
        assert!(console.work_ram() == &state[16..16 + 0x2_0000]);
        let mut frame = |pad| {
            console.audio().clear();
            for _ in 0..10 {
                console.run_frame([pad, 0], true);
            }
            let loud = console.audio().iter().any(|s| s.unsigned_abs() > 1000);
            (console.picture().0[0], loud)
        };
        let (first, loud) = frame(0);
        assert!(loud, "version {version} lost its tone");
        assert_ne!(first, frame(0).0, "version {version} stands still");
        assert_ne!(frame(0).0 & 0xFF, frame(0x1000).0 & 0xFF);
    }
}

/// Run once for a new version: `cargo test -p nostyra-snes write_state -- --ignored`.
#[test]
#[ignore = "writes the fixture of the current version"]
fn write_state_of_this_version() {
    let mut console = test_rom();
    console.battery_ram().fill(0);
    console.battery_ram()[0] = 0x40;
    for _ in 0..100 {
        console.run_frame([0; 2], true);
    }
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    let path = fixture(VERSION);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create_new(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    std::io::Write::write_all(&mut file, &state).unwrap();
    file.finish().unwrap();
}
