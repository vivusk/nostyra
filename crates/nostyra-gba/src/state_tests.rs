//! States of earlier versions have to stay readable, and damaged ones must do no harm.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{SavedState, StateCodec};

use crate::cartridge::Cartridge;
use crate::console::Console;
use crate::save_state::VERSION;
use crate::test_programs::{console, noisy_console, seeds, state, Random};

/// What each version saves. Only add rows: a changed one means that states made by a release
/// can no longer be read. New or changed fields belong behind `since` with a new `VERSION`.
const LAYOUTS: [u64; VERSION as usize] = [0xA0FD_8A23_037B_D9C3];

#[test]
fn released_state_layouts_never_change() {
    let layouts: Vec<u64> = (1..=VERSION)
        .map(|version| {
            let mut codec = StateCodec::describe(version);
            console(b"", &[]).sync_state(&mut codec, 0x8000);
            codec.fingerprint()
        })
        .collect();
    assert!(layouts == LAYOUTS, "now {layouts:#X?}");
}

/// Names of the libraries for each kind of backup memory.
const MEMORIES: [&[u8]; 4] = [b"SRAM_V113", b"FLASH_V126", b"FLASH1M_V102", b"EEPROM_V124"];

#[test]
fn a_loaded_state_goes_on_as_the_console_did() {
    for (seed, memory) in seeds().zip(MEMORIES.iter().cycle()) {
        let mut console = noisy_console(memory, seed);
        console.battery_ram().fill(0x3C);
        for frame in 0..3 {
            console.run_frame(frame, true);
        }
        let saved = state(&mut console);
        let mut other = noisy_console(memory, seed);
        // Whatever it did before.
        other.run_frame(0x3FF, true);
        assert!(other.load_state(&saved), "seed {seed}");
        let again = state(&mut other);
        let differs = saved.iter().zip(&again).position(|(a, b)| a != b);
        assert_eq!(differs, None, "seed {seed}: first different byte");
        for frame in 0..4 {
            console.run_frame(frame, true);
            other.run_frame(frame, true);
            assert!(
                state(&mut console) == state(&mut other),
                "seed {seed}: state"
            );
            assert!(console.picture() == other.picture(), "seed {seed}: picture");
        }
    }
}

/// Loading brings the start time of a timer forward if it is more than 2^26 clocks (240
/// frames) back, so states of a console that was reloaded can differ there. Online play
/// reloads at any time and compares memory with the other player's: nothing else may differ,
/// neither at once nor later, when the timers are switched on again.
#[test]
fn a_reload_long_after_the_start_only_moves_times_of_timers_that_are_off() {
    let mut moved = 0;
    for (seed, memory) in seeds().zip(MEMORIES.iter().cycle()) {
        let mut console = noisy_console(memory, seed);
        for frame in 0..250 {
            console.run_frame(frame & 0x3FF, false);
        }
        let mut reloaded = noisy_console(memory, seed);
        assert!(reloaded.load_state(&state(&mut console)), "seed {seed}");
        for frame in 250..300 {
            // As after a wrong guess: a frame with other keys, then back.
            let before = state(&mut reloaded);
            reloaded.run_frame(!frame & 0x3FF, false);
            assert!(reloaded.load_state(&before), "seed {seed}");
            console.run_frame(frame & 0x3FF, false);
            reloaded.run_frame(frame & 0x3FF, false);
            let name = format!("seed {seed}, frame {frame}");
            assert!(console.work_ram() == reloaded.work_ram(), "{name}");
            assert!(console.battery_ram() == reloaded.battery_ram(), "{name}");
            let (a, b) = (state(&mut console), state(&mut reloaded));
            let differ = a.iter().zip(&b).filter(|(a, b)| a != b).count();
            assert!(differ <= 16, "{name}: {differ} bytes of the states");
            moved = moved.max(differ);
        }
    }
    println!("at most {moved} bytes of a state differ");
}

#[test]
fn damaged_states_do_no_harm() {
    for (seed, memory) in seeds().zip(MEMORIES.iter().cycle()) {
        let mut random = Random(seed * 99 + 1);
        let mut console = noisy_console(memory, seed);
        console.backup.expect_bits(17);
        for _ in 0..random.below(3) {
            console.run_frame(0, true);
        }
        let saved = state(&mut console);
        // Memories fill most of it: what counts is between video and backup memory, and
        // behind that.
        let front = 16 + 0x6_0800;
        let small = saved.len() - front - console.battery_ram().len();
        for _ in 0..6 {
            let mut damaged = saved.clone();
            for _ in 0..1 + random.below(12) {
                let place = random.below(small as u32) as usize;
                let place = if random.below(2) == 0 {
                    front + place
                } else {
                    saved.len() - 1 - place
                };
                damaged[place] = [0, 0xFF, 0x80, random.next() as u8][random.below(4) as usize];
            }
            if console.load_state(&damaged) {
                for renders in [true, false, true] {
                    console.audio().clear();
                    console.run_frame(0x3FF, renders);
                    let samples = console.audio().len() / 2;
                    assert!(samples < 4400, "seed {seed}: {samples} samples in a frame");
                }
            }
        }
        assert!(!console.load_state(&saved[..saved.len() - 1]));
        assert!(console.load_state(&saved));
        assert!(state(&mut console) == saved, "seed {seed}");
    }
}

#[test]
fn states_of_newer_cores_are_refused() {
    let mut console = console(b"", &[]);
    let mut saved = state(&mut console);
    for version in [0, VERSION + 1, u32::MAX] {
        saved[8..12].copy_from_slice(&version.to_le_bytes());
        assert!(!console.load_state(&saved));
    }
}

const ROM: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.gba");

fn fixture(version: u32) -> std::path::PathBuf {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/states/nostyra_gba"
    );
    std::path::Path::new(folder).join(format!("v{version}.state.gz"))
}

/// Real files, written by each version 100 frames into the project's test ROM.
#[test]
fn states_written_by_every_version_go_on() {
    for version in 1..=VERSION {
        let file = std::fs::File::open(fixture(version)).unwrap();
        let mut saved = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut saved).unwrap();
        assert_eq!(saved[8..12], version.to_le_bytes());
        let mut console = Console::new(&Cartridge::parse(ROM).unwrap());
        console.battery_ram().fill(0);
        assert!(console.load_state(&saved), "version {version}");
        assert_eq!(console.battery_ram()[..2], [0x41, 0xA5]);
        let mut show = |keys| {
            console.audio().clear();
            for _ in 0..10 {
                console.run_frame(keys, true);
            }
            let loud = console.audio().iter().any(|s| s.unsigned_abs() > 1000);
            assert!(loud, "version {version} lost its tone");
            console.picture().to_vec()
        };
        let first = show(0);
        assert!(first != show(0), "version {version} stands still");
        assert!(show(0) != show(8), "no reaction to a button");
    }
}

/// Run once for a new version: `cargo test -p nostyra-gba write_state -- --ignored`.
#[test]
#[ignore = "writes the fixture of the current version"]
fn write_state_of_this_version() {
    let mut console = Console::new(&Cartridge::parse(ROM).unwrap());
    console.battery_ram()[..2].copy_from_slice(&[0x40, 0xA5]);
    for _ in 0..100 {
        console.run_frame(0, true);
    }
    let path = fixture(VERSION);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create_new(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    std::io::Write::write_all(&mut file, &state(&mut console)).unwrap();
    file.finish().unwrap();
}
