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
    0xFC1A46FC56164C74,
    0x2E37AA10D8886F46,
    0x901917BDE619A326,
    0xBDCDC80580B91354,
    0xFC1A46FC56164C74,
    0x62A7D79F13289DA,
    0x720AC5C672F59248,
    0x981D6E88BCF9CB3B,
    0xBDCDC80580B91354,
    0x98DB6F9DC72E18B2,
    0x98DB6F9DC72E18B2,
    0xFC1A46FC56164C74,
    0x2A855517EE4F46B4,
    0x2D3DD5ECF0B80922,
    0x2D3DD5ECF0B80922,
    0x99724BA1D4EF08D5,
    0xDA396BC1D6002B8E,
    0x34BAA036202D95C5,
    0xA22EF1A7EBB550A5,
    0x34BAA036202D95C5,
    0xE6563436471C0E5F,
    0x34BAA036202D95C5,
    0xE6563436471C0E5F,
    0x2816847C04E29272,
    0x10F13CBBBDB2D2E6,
    0xBDCDC80580B91354,
    0x8D91B35B6C8B9ABB,
    0x62A7D79F13289DA,
    0xCAF4CDF9C5F8CF94,
    0x62A7D79F13289DA,
    0x62A7D79F13289DA,
    0x10F13CBBBDB2D2E6,
    0xFC1A46FC56164C74,
    0x1D3549D4C93B0A99,
    0xAD70097E5B2D44A3,
    0xFC1A46FC56164C74,
    0xE5B5CCA92285FCFF,
    0x9EE6242E1A6627F2,
    0xC33E36C5AE3ED3BB,
    0xFC1A46FC56164C74,
    0x8E1E00632F5FB178,
    0xCBBB7FD31FB1F683,
    0x781628DB9823A341,
    0xEDABC6D1D172ED72,
    0x7D8F33ECDFFA86D,
    0x875DBFD5E144BF73,
    0xFC1A46FC56164C74,
    0xFC1A46FC56164C74,
    0xFC1A46FC56164C74,
    0xAE1E7EA72BEC2C68,
    0x97EBB89E0A0A4360,
    0x841B5FE6CFAE6BC6,
    0xCAF4CDF9C5F8CF94,
    0xCAF4CDF9C5F8CF94,
    0x875DBFD5E144BF73,
    0xFC1A46FC56164C74,
    0xCBBB7FD31FB1F683,
    0xBDCDC80580B91354,
    0xBDCDC80580B91354,
    0x875DBFD5E144BF73,
    0xFC1A46FC56164C74,
    0xCAF4CDF9C5F8CF94,
    0xFC1A46FC56164C74,
    0x62A7D79F13289DA,
    0xE52F55CA7B2ED9BA,
    0xCAF4CDF9C5F8CF94,
    0xFC1A46FC56164C74,
    0xFC1A46FC56164C74,
    0x7D8F33ECDFFA86D,
    0xFC1A46FC56164C74,
    0x528FE9AD183857E1,
    0x875DBFD5E144BF73,
    0x2E37AA10D8886F46,
    0x1D3549D4C93B0A99,
    0xCDB6B5C4EDB28BA1,
    0xBDCDC80580B91354,
    0xCAF4CDF9C5F8CF94,
    0xDCFA4D59AE18A442,
    0xEDABC6D1D172ED72,
    0x45686BCFADF38BEA,
    0xEDABC6D1D172ED72,
    0xFC1A46FC56164C74,
    0xFC1A46FC56164C74,
    0xFC1A46FC56164C74,
    0x875DBFD5E144BF73,
    0xAE1E7EA72BEC2C68,
    0x7158FAC364255118,
    0x7158FAC364255118,
    0xFC1A46FC56164C74,
    0x287017981957F5D0,
    0xBDCDC80580B91354,
    0x64878BEA96EB3B92,
    0xFC1A46FC56164C74,
    0xBDCDC80580B91354,
    0xE52F55CA7B2ED9BA,
    0xFC1A46FC56164C74,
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
