//! States of earlier versions have to stay readable.

use crate::cartridge::Cartridge;
use crate::console::Console;
use crate::fuzz_tests::{console, rom, state, BOARDS};
use crate::save_state::VERSION;
use nostyra_core_kit::{SavedState, StateCodec};

/// What each version saves, as one fingerprint per board of the list. Only add rows and, for
/// new boards, columns: a changed one means that states made by a release can no longer be
/// read. New or changed fields belong behind `since` with a new `VERSION`.
const LAYOUTS: [[u64; BOARDS.len()]; VERSION as usize] = [[
    0x89F8DE41B6E46D20,
    0x619372ADFA06616A,
    0x5D6B554A64CC7B0A,
    0x260415E46C857CC0,
    0x89F8DE41B6E46D20,
    0xC0F3D091BC6376EE,
    0x265BCD3E55DD53BF,
    0x260415E46C857CC0,
    0xB9F7EDEE7120C5C6,
    0xB9F7EDEE7120C5C6,
    0x89F8DE41B6E46D20,
    0x6EDB40961BBC1260,
    0x12F6BEDFAA8412EE,
    0x12F6BEDFAA8412EE,
    0xEBD47CA7DB3B6F39,
    0xB00F3173B0C946DA,
    0x884379B54968D941,
    0x49C1D1A4E630C561,
    0x884379B54968D941,
    0x5E9CC386652657A3,
    0x884379B54968D941,
    0x5E9CC386652657A3,
    0x84CEE3D17118EEDE,
    0x9974290B3ED608CA,
    0x260415E46C857CC0,
    0x4114AA2743CC25A7,
    0xC0F3D091BC6376EE,
    0x888F57CA51AB700,
    0xC0F3D091BC6376EE,
    0xC0F3D091BC6376EE,
    0x9974290B3ED608CA,
    0x89F8DE41B6E46D20,
    0x3177E56A6B256BAD,
    0x7AE2994E0A96EA7,
    0x89F8DE41B6E46D20,
    0x3678815265A094AB,
    0xF1E5F805479E14E,
    0x7D8F22E28D4AE987,
    0x89F8DE41B6E46D20,
    0xB1C0B0EE50F23E1C,
    0xA7957BA5C8F3C52F,
    0x3B0625C13E8D8805,
    0xAD24916EE8800446,
    0x92A1D7E701E8F689,
    0x4C6C97C2B60CF17F,
    0x89F8DE41B6E46D20,
    0x89F8DE41B6E46D20,
    0x89F8DE41B6E46D20,
    0xAE491BF9FF74404C,
    0xCFED8AF65AC01EB8,
    0x40172EE5D1DBA0AA,
    0x888F57CA51AB700,
    0x888F57CA51AB700,
    0x4C6C97C2B60CF17F,
    0x89F8DE41B6E46D20,
    0xA7957BA5C8F3C52F,
    0x260415E46C857CC0,
    0x260415E46C857CC0,
    0x4C6C97C2B60CF17F,
    0x89F8DE41B6E46D20,
    0x888F57CA51AB700,
    0x89F8DE41B6E46D20,
    0xC0F3D091BC6376EE,
    0x97B763EB2E0EC8E,
    0x888F57CA51AB700,
    0x89F8DE41B6E46D20,
    0x89F8DE41B6E46D20,
    0x92A1D7E701E8F689,
    0x89F8DE41B6E46D20,
    0x5DCC95783A124ED5,
    0x4C6C97C2B60CF17F,
    0x619372ADFA06616A,
    0x3177E56A6B256BAD,
    0x86AA45F5FADAE795,
    0x260415E46C857CC0,
    0x888F57CA51AB700,
    0xA1AF4060C78CD30E,
    0xAD24916EE8800446,
    0xC7ECCCDF3CE5A93E,
    0xAD24916EE8800446,
    0x89F8DE41B6E46D20,
    0x89F8DE41B6E46D20,
    0x89F8DE41B6E46D20,
    0x4C6C97C2B60CF17F,
    0xAE491BF9FF74404C,
    0x690DD145311DD2FC,
    0x690DD145311DD2FC,
    0x89F8DE41B6E46D20,
    0xB13E6E9277BA0D3C,
    0x260415E46C857CC0,
    0xDB160302F9FF0356,
    0x89F8DE41B6E46D20,
    0x260415E46C857CC0,
    0x97B763EB2E0EC8E,
    0x89F8DE41B6E46D20,
]];

fn cartridge(index: usize) -> Console {
    let (mapper, submapper, chr_rom) = BOARDS[index];
    console(&rom(mapper, submapper, chr_rom))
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
            (0..BOARDS.len()).map(describe).collect()
        })
        .collect();
    for (version, (found, known)) in layouts.iter().zip(&LAYOUTS).enumerate() {
        for ((mapper, submapper, _), (found, known)) in BOARDS.iter().zip(found.iter().zip(known)) {
            assert!(
                found == known,
                "version {} of mapper {mapper}.{submapper} is not what it was; all are now \
                 {layouts:#X?}",
                version + 1
            );
        }
    }
}

#[test]
fn a_state_with_other_battery_ram_still_loads() {
    let mut console = test_rom();
    let size = console.battery_ram().len();
    console.battery_ram().fill(7);
    console.work_ram().fill(9);
    let state = state(&mut console);
    // The same state from a time when the core gave the cartridge twice as much, or half.
    let ram = 16 + 0x800;
    let mut long = state.clone();
    long.splice(ram + size..ram + size, vec![1; size]);
    let mut short = state.clone();
    short.drain(ram + size / 2..ram + size);
    for (mut state, saved) in [(long, size * 2), (short, size / 2)] {
        state[12..16].copy_from_slice(&(saved as u32).to_le_bytes());
        let mut other = test_rom();
        other.battery_ram().fill(5);
        assert!(!other.load_state(&state[..state.len() - 1]));
        assert!(other.load_state(&state));
        let kept = saved.min(size);
        assert!(other.battery_ram()[..kept].iter().all(|&byte| byte == 7));
        assert!(other.battery_ram()[kept..].iter().all(|&byte| byte == 5));
        assert!(other.work_ram() == console.work_ram());
        assert_eq!(other.cpu.pc, console.cpu.pc);
        assert_eq!(other.cpu.status(), console.cpu.status());
    }
}

#[test]
fn a_state_of_a_newer_core_or_another_region_is_refused() {
    let mut console = test_rom();
    let good = state(&mut console);
    for version in [0, VERSION + 1, u32::MAX] {
        let mut state = good.clone();
        state[8..12].copy_from_slice(&version.to_le_bytes());
        assert!(!console.load_state(&state));
    }
    let pal = Cartridge::parse(ROM, Some("Test (Europe)")).unwrap();
    assert!(!Console::new(&pal).unwrap().load_state(&good));
}

/// Games with a Namco 163 can keep their save in its sound RAM.
#[test]
fn the_sound_chips_ram_is_saved() {
    let mut file = rom(19, 0, true);
    // An old header with a battery says nothing about RAM.
    file[7] &= 0xF0;
    file[8..16].fill(0);
    let mut console = console(&file);
    let size = console.battery_ram().len();
    assert_eq!(size, 0x2080);
    console.battery_ram()[0x2000..].fill(0x5A);
    // Selects byte 0x10 of the RAM and writes to it.
    let program = [
        0xA9, 0x10, 0x8D, 0x00, 0xF8, 0xA9, 0x77, 0x8D, 0x00, 0x48, 0x4C, 0x0A, 0x03,
    ];
    console.work_ram()[0x300..][..program.len()].copy_from_slice(&program);
    console.run_frame(true);
    // The upper half is where the chip keeps count of its channels.
    let mut expected = [0x5A; 0x40];
    expected[0x10] = 0x77;
    assert_eq!(console.battery_ram()[0x2000..0x2040], expected);
}

const ROM: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.nes");

fn fixture(version: u32) -> std::path::PathBuf {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/states/nostyra_nes"
    );
    std::path::Path::new(folder).join(format!("v{version}.state.gz"))
}

fn test_rom() -> Console {
    Console::new(&Cartridge::parse(ROM, None).unwrap()).unwrap()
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
        assert!(console.load_state(&state), "version {version}");
        assert_eq!(console.battery_ram()[..2], [0x41, 0xA5]);
        assert!(console.work_ram() == &state[16..16 + 0x800]);
        let mut frames = |buttons| {
            console.audio().clear();
            console.hold_buttons([buttons, 0, 0, 0], false);
            for _ in 0..12 {
                console.run_frame(true);
            }
            let loud = console.audio().iter().any(|s| s.unsigned_abs() > 1000);
            let color = console.pixels()[0];
            console.run_frame(true);
            assert_ne!(color, console.pixels()[0], "version {version} stands still");
            (color, loud)
        };
        let (dark, loud) = frames(0);
        assert!(loud, "version {version} lost its tone");
        // Twelve hues later but one: any button makes them brighter.
        assert_ne!(dark, frames(1).0);
    }
}

/// Run once for a new version: `cargo test -p nostyra-nes write_state -- --ignored`.
#[test]
#[ignore = "writes the fixture of the current version"]
fn write_state_of_this_version() {
    let mut console = test_rom();
    console.battery_ram().fill(0);
    console.battery_ram()[0] = 0x40;
    for _ in 0..100 {
        console.run_frame(true);
    }
    let state = state(&mut console);
    let path = fixture(VERSION);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create_new(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    std::io::Write::write_all(&mut file, &state).unwrap();
    file.finish().unwrap();
}
