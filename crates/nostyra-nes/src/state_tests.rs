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
    0x4B3BBC9C79FB620C,
    0xC777E512D678810E,
    0x23EF83CA59DC8FEE,
    0xC0FC9A286A2C86EC,
    0x4B3BBC9C79FB620C,
    0xA06C1F7397385B32,
    0x6C93A2AF74E72E28,
    0x8FF703C7FAE88303,
    0xC0FC9A286A2C86EC,
    0xBF4B58E10783984A,
    0xBF4B58E10783984A,
    0x4B3BBC9C79FB620C,
    0xAD14B14B3FF5A94C,
    0x89EBF59A4172D9E4,
    0x89EBF59A4172D9E4,
    0x14355001DC58D10D,
    0x3D6C0EA296D87076,
    0x165B62E9DB3548BD,
    0xAC10999DEB73211D,
    0x165B62E9DB3548BD,
    0x39F1C0F0C6FB86A7,
    0x165B62E9DB3548BD,
    0x39F1C0F0C6FB86A7,
    0x2BBAD5655D5158BA,
    0x8F26726315A8D04E,
    0xC0FC9A286A2C86EC,
    0x1B0F250928B70503,
    0xA06C1F7397385B32,
    0xE3F179DC37D2872C,
    0xA06C1F7397385B32,
    0xA06C1F7397385B32,
    0x8F26726315A8D04E,
    0x4B3BBC9C79FB620C,
    0x5153AC06E9D2B791,
    0xBD23027DA912375B,
    0x4B3BBC9C79FB620C,
    0x32926C115BCCF3D7,
    0xB210C1D28083B14A,
    0xD20CA8B92D3A3513,
    0x4B3BBC9C79FB620C,
    0x2CBA4842BBA2D8E0,
    0x21DF2153A489CE7B,
    0x3C508F53FECBEE39,
    0xEB27DE7D2B4DFB4A,
    0x563D07768E408E85,
    0x2526C8AB7B144E9B,
    0x4B3BBC9C79FB620C,
    0x4B3BBC9C79FB620C,
    0x4B3BBC9C79FB620C,
    0xF36D87C01BEF89A,
    0x8FCAB5AD38C6D98C,
    0xF63570166D68335E,
    0xE3F179DC37D2872C,
    0xE3F179DC37D2872C,
    0x2526C8AB7B144E9B,
    0x4B3BBC9C79FB620C,
    0x21DF2153A489CE7B,
    0xC0FC9A286A2C86EC,
    0xC0FC9A286A2C86EC,
    0x2526C8AB7B144E9B,
    0x4B3BBC9C79FB620C,
    0xE3F179DC37D2872C,
    0x4B3BBC9C79FB620C,
    0xA06C1F7397385B32,
    0xD7C3658322743112,
    0xE3F179DC37D2872C,
    0x4B3BBC9C79FB620C,
    0x4B3BBC9C79FB620C,
    0x563D07768E408E85,
    0x4B3BBC9C79FB620C,
    0x351F3158A73F9449,
    0x2526C8AB7B144E9B,
    0xC777E512D678810E,
    0x5153AC06E9D2B791,
    0x865B1D1B89D8F109,
    0xC0FC9A286A2C86EC,
    0xE3F179DC37D2872C,
    0xAFF09A4C538361A,
    0xEB27DE7D2B4DFB4A,
    0xC84D16A5F29FCA22,
    0xEB27DE7D2B4DFB4A,
    0x4B3BBC9C79FB620C,
    0x4B3BBC9C79FB620C,
    0x4B3BBC9C79FB620C,
    0x2526C8AB7B144E9B,
    0xF36D87C01BEF89A,
    0x8FDACF518E3902C0,
    0x8FDACF518E3902C0,
    0x4B3BBC9C79FB620C,
    0x3F09836F26575CE8,
    0xC0FC9A286A2C86EC,
    0xD579E81C828D0C1A,
    0x4B3BBC9C79FB620C,
    0xC0FC9A286A2C86EC,
    0xD7C3658322743112,
    0x4B3BBC9C79FB620C,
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
