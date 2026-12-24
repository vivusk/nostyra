//! States of earlier versions have to stay readable, and damaged ones must do no harm.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{SavedState, StateCodec};

use crate::cartridge::Content;
use crate::console::{Console, FRAME};
use crate::save_state::VERSION;
use crate::test_programs::{console, seeds, state, store, Random};

const CARTRIDGE: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.lnx");

/// What each version saves, as fingerprints for a cartridge with an EEPROM and one without.
/// Only add rows: a changed one means that states made by a release can no longer be read.
/// New or changed fields belong behind `since` with a new `VERSION`.
const LAYOUTS: [[u64; 2]; VERSION as usize] = [[0x53A7C005C0B63895, 0x9DBC578B3A276376]];

fn cartridge(with_eeprom: bool) -> Console {
    let mut file = CARTRIDGE.to_vec();
    if !with_eeprom {
        file[60] = 0;
    }
    Console::new(Content::parse(&file).unwrap())
}

#[test]
fn released_state_layouts_never_change() {
    let layouts: Vec<[u64; 2]> = (1..=VERSION)
        .map(|version| {
            [true, false].map(|with_eeprom| {
                let mut console = cartridge(with_eeprom);
                let battery_ram = console.battery_ram().len();
                let mut codec = StateCodec::describe(version);
                console.sync_state(&mut codec, battery_ram);
                codec.fingerprint()
            })
        })
        .collect();
    assert!(
        layouts == LAYOUTS,
        "a version is not what it was; all are now {layouts:#X?}"
    );
}

#[test]
fn the_console_comes_back_as_it_was() {
    let mut console = cartridge(true);
    console.battery_ram().fill(0x3C);
    for _ in 0..70 {
        console.run_frame(true);
    }
    let saved = state(&mut console);
    let mut other = cartridge(true);
    assert!(other.load_state(&saved));
    assert!(other.battery_ram() == console.battery_ram());
    assert!(state(&mut other) == saved);
    console.audio().clear();
    for _ in 0..5 {
        console.run_frame(true);
        other.run_frame(true);
    }
    assert!(other.pixels() == console.pixels());
    assert!(state(&mut other) == state(&mut console));
}

#[test]
fn other_states_are_refused() {
    let mut console = cartridge(true);
    let mut saved = state(&mut console);
    for version in [0, VERSION + 1, u32::MAX] {
        saved[8..12].copy_from_slice(&version.to_le_bytes());
        assert!(!console.load_state(&saved));
    }
    let saved = state(&mut console);
    assert!(!console.load_state(&saved[..saved.len() - 1]));
    let mut saved = state(&mut console);
    saved[3] ^= 1;
    assert!(!console.load_state(&saved));
}

fn fixture(version: u32) -> std::path::PathBuf {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/states/nostyra_lynx"
    );
    std::path::Path::new(folder).join(format!("v{version}-lnx.state.gz"))
}

/// Real files, written by each version 100 frames into the project's test ROM.
#[test]
fn states_written_by_every_version_go_on() {
    for version in 1..=VERSION {
        let file = std::fs::File::open(fixture(version)).unwrap();
        let mut saved = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut saved).unwrap();
        assert_eq!(saved[8..12], version.to_le_bytes());
        let mut console = cartridge(true);
        assert!(console.load_state(&saved), "version {version}");
        assert!(console.work_ram()[..] == saved[16..16 + 0x1_0000]);
        assert_eq!(console.battery_ram()[..3], [0x40, 0xA5, 0xFF]);
        let mut show = |buttons| {
            console.audio().clear();
            console.hold_buttons(buttons, 0);
            for _ in 0..10 {
                console.run_frame(true);
            }
            let loud = console.audio().iter().any(|s| s.unsigned_abs() > 500);
            assert!(loud, "version {version} lost its tone");
            console.pixels().to_vec()
        };
        let first = show(0);
        assert!(first != show(0), "version {version} stands still");
        assert!(show(0) != show(0x10), "no reaction to a button");
    }
}

/// Run once for a new version: `cargo test -p nostyra-lynx write_state -- --ignored`.
#[test]
#[ignore = "writes the fixture of the current version"]
fn write_state_of_this_version() {
    let mut console = cartridge(true);
    console.battery_ram()[..2].copy_from_slice(&[0x40, 0xA5]);
    for _ in 0..100 {
        console.run_frame(true);
    }
    let path = fixture(VERSION);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create_new(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    std::io::Write::write_all(&mut file, &state(&mut console)).unwrap();
    file.finish().unwrap();
}

#[test]
fn a_damaged_cartridge_counter_does_not_overflow() {
    let mut console = cartridge(true);
    console.bus.address.count = u16::MAX;
    let saved = state(&mut console);
    assert!(console.load_state(&saved));
    console.bus.address.strobe(false, false);
    console.bus.address.advance();
    assert_eq!(console.bus.address.count, 0);
}

/// Channels that alternate too fast to be heard are played as silence. A state has to say so,
/// also when the channel was stopped since.
#[test]
fn silenced_channels_stay_silent_after_loading() {
    for stopped in [false, true] {
        let mut program = vec![0x78];
        // Volume, feedback of the last bit alone, 5 microseconds.
        for (address, value) in [(0xFD20, 100), (0xFD21, 1), (0xFD24, 4), (0xFD25, 0x18)] {
            store(&mut program, address, value);
        }
        program.extend([0xA2, 200, 0xCA, 0xD0, 0xFD]);
        if stopped {
            store(&mut program, 0xFD25, 0);
        }
        program.extend([0x80, 0xFE]);
        let mut console = console(&program, &[]);
        for _ in 0..30 {
            console.run_frame(true);
            let saved = state(&mut console);
            assert!(console.load_state(&saved));
        }
        assert!(console.bus.sound.channels[0].output != 0);
        let silent = console.audio().iter().all(|&sample| sample == 0);
        assert!(silent, "stopped: {stopped}");
    }
}

/// A program that works the EEPROM, the cartridge and any registers all the time.
fn busy_program(random: &mut Random) -> Vec<u8> {
    let mut program = vec![0x78];
    store(&mut program, 0xFD8A, 0x1A);
    for _ in 0..60 {
        let (value, other) = (random.byte(), random.byte());
        match random.below(5) {
            0 => store(&mut program, 0xFD8B, value),
            1 => {
                store(&mut program, 0xFD87, 1 | value & 2);
                store(&mut program, 0xFD87, value & 2);
            }
            // LDX #other; LDA RCART0; DEX; BNE.
            2 => program.extend([0xA2, other, 0xAD, 0xB2, 0xFC, 0xCA, 0xD0, 0xFA]),
            3 => store(&mut program, 0xFD00 | u16::from(value), other),
            _ => store(&mut program, 0xFC00 | u16::from(value), other),
        }
    }
    let [low, high] = BUSY.to_le_bytes();
    program.extend([0x4C, low, high]);
    program
}

/// Where that program is.
const BUSY: u16 = 0x4000;

/// Whatever is in a file, the game may go wrong but must not take the program down with it.
fn load_damaged(seed: u32) {
    let mut random = Random(seed.wrapping_mul(3571) + 99);
    let mut file = CARTRIDGE.to_vec();
    file[60] = [0, 1, 2, 3, 4, 5, 0x81, 0x82, 0x83, 0x84, 0x85][random.below(11) as usize];
    file[59] = random.below(2) as u8;
    let mut console = Console::new(Content::parse(&file).unwrap());
    for _ in 0..random.below(3) {
        console.run_frame(true);
    }
    let mut saved = state(&mut console);
    let start = 16 + console.work_ram().len() + console.battery_ram().len();
    let most = [40, 12, 4, 1][random.below(4) as usize];
    let ones = random.chance(8);
    for byte in &mut saved[start..] {
        if ones {
            *byte = 0xFF;
        } else if random.chance(most) {
            *byte = random.byte();
        }
    }
    let program = random.below(3);
    if program == 0 {
        // Programs that do anything.
        for byte in &mut saved[16..16 + 0x1_0000] {
            *byte = random.byte();
        }
    }
    console.load_state(&saved);
    if program == 1 {
        let code = busy_program(&mut random);
        console.work_ram()[usize::from(BUSY)..][..code.len()].copy_from_slice(&code);
        console.cpu.pc = BUSY;
    }
    console.audio().clear();
    for frame in 0..4 {
        console.hold_buttons(0xFF * (frame & 1), 0);
        console.run_frame(frame != 1);
        assert!(console.audio().len() < 4 * 2 * 900, "seed {seed}");
        state(&mut console);
    }
}

#[test]
fn damaged_states_stop_nothing() {
    let seeds = seeds(400);
    std::thread::scope(|scope| {
        for first in 0..4 {
            scope.spawn(move || (first..seeds).step_by(4).for_each(load_damaged));
        }
    });
}

#[test]
fn a_frame_ends_whatever_the_timers_do() {
    let stopped = [(0xFD09, 0), (0xFD01, 0)];
    let shortest = [(0xFD00, 0), (0xFD01, 0x98), (0xFD08, 0), (0xFD09, 0x9F)];
    let mut programs = vec![vec![]];
    for settings in [&stopped[..], &shortest] {
        let mut program = vec![0x78];
        for &(address, value) in settings {
            store(&mut program, address, value);
        }
        programs.push(program);
    }
    for mut program in programs {
        // BRA to itself; interrupts are taken again and again: CLI before it, RTI at $0180.
        program.extend([0x58, 0x80, 0xFE]);
        let mut console = console(&program, &[(0x0180, &[0x40]), (0xFFFE, &[0x80, 0x01])]);
        console.bus.map = 0x08;
        for _ in 0..20 {
            let before = console.clock;
            console.run_frame(true);
            let took = console.clock - before;
            assert!((took - FRAME).abs() < FRAME / 100, "{took}");
        }
    }
}
