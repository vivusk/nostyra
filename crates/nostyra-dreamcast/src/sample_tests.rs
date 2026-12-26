//! Real states, one written by each version with every part of the console at work: later
//! versions have to read them and go on.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use nostyra_core_kit::{Machine, SavedState, StateCodec, StateItem};

use crate::aica::tests::random_machine;
use crate::console::Console;
use crate::disc::Discs;
use crate::gdrom::progress;
use crate::save_state::VERSION;
use crate::state_tests::{state, step};

/// What each version saves. Once a version is released its row stays: a changed one means that
/// states of players can no longer be read.
const LAYOUTS: [u64; VERSION as usize] = [0x3707_2048_B407_627D];

/// What a state, the picture and the sound come to, twelve frames after the file of each version
/// was loaded. Another number means that the emulation does something else than before: change
/// it only if that was the aim. The files themselves never change.
const AFTERWARDS: [u64; VERSION as usize] = [0x9783_3F37_6B62_B9E6];

const PLAY_TRACKS: u32 = 20;
/// Of the vibration pack in the second controller: strong, and it goes on.
const SHAKES: [u8; 4] = [0x11, 0x70, 7, 0];

fn asset(name: &str) -> PathBuf {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-assets");
    Path::new(folder).join(name)
}

/// The program that loads the chips as heavily as games do, with two discs in the drive.
fn console() -> Console {
    let mut console = Console::open(&asset("roms/nostyra-test-dc-load.elf")).unwrap();
    console.bus.drive.discs = Discs::open(&asset("roms/nostyra-test-dc.m3u")).unwrap();
    console
}

fn fixture(version: u32) -> PathBuf {
    asset(&format!("states/nostyra_dreamcast/v{version}.state.gz"))
}

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    })
}

/// Another byte in every place and on every card.
fn mark(card: usize, at: usize) -> u8 {
    ((at as u32 / 64 + 1).wrapping_mul(0x9E37_79B1 + card as u32) >> 24) as u8
}

fn pixels(console: &mut Console) -> Vec<u8> {
    let dots = console.picture().pixels.iter();
    dots.flat_map(|dot| dot.to_le_bytes()).collect()
}

fn bytes(save: impl Fn(&mut StateCodec<'_>)) -> Vec<u8> {
    let mut size = StateCodec::measure(0, VERSION);
    save(&mut size);
    let mut bytes = vec![0; size.position()];
    save(&mut StateCodec::save(&mut bytes, 0, VERSION));
    bytes
}

fn item(item: &mut impl StateItem) -> Vec<u8> {
    let item = std::cell::RefCell::new(item);
    bytes(|codec| codec.item(&mut **item.borrow_mut()))
}

/// Everything but the two large memories, by its name.
fn parts(console: &mut Console) -> [(&'static str, Vec<u8>); 10] {
    let bus = &mut console.bus;
    let pvr = std::cell::RefCell::new(&mut bus.pvr);
    let video = bytes(|codec| pvr.borrow_mut().sync(codec));
    [
        ("CPU", item(&mut console.cpu)),
        ("halves", item(&mut bus.pvr.vram.halves)),
        ("events", item(&mut bus.due)),
        ("ASIC", item(&mut bus.asic)),
        ("on chip", item(&mut bus.onchip)),
        ("video", video),
        ("Maple", item(&mut bus.maple)),
        ("drive", item(&mut bus.drive)),
        ("sound", item(&mut bus.aica)),
        ("own cache", bus.own_cache.to_vec()),
    ]
}

#[test]
fn released_state_layouts_never_change() {
    let layouts: Vec<u64> = (1..=VERSION)
        .map(|version| {
            let mut codec = StateCodec::describe(version);
            console().sync_state(&mut codec, 0);
            codec.fingerprint()
        })
        .collect();
    assert!(layouts == LAYOUTS, "now {layouts:#X?}");
}

#[test]
fn states_written_by_every_version_go_on() {
    for version in 1..=VERSION {
        let file = std::fs::File::open(fixture(version)).unwrap();
        let mut saved = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut saved).unwrap();
        assert_eq!(saved[8..12], version.to_le_bytes());
        let mut console = console();
        let fresh = parts(&mut console);
        assert!(console.load_state(&saved), "version {version}");
        if version == VERSION {
            assert!(state(&mut console) == saved, "something was changed");
        }
        for ((name, now), (_, fresh)) in parts(&mut console).into_iter().zip(fresh) {
            assert!(now != fresh, "version {version}: {name} as at power-on");
        }
        for (number, card) in console.bus.maple.cards.iter().enumerate() {
            let mut bytes = card.data.iter().enumerate();
            assert!(bytes.all(|(at, &byte)| byte == mark(number, at)));
        }
        // The motor of the second controller turns, and the second disc plays its music.
        assert!(console.rumble()[1][0] > 0, "version {version}");
        assert_eq!(console.bus.drive.discs.current, 1);
        assert_eq!(console.bus.drive_status(), 3, "version {version}");

        let (mut pictures, mut heard) = (HashSet::new(), Vec::new());
        for _ in 0..12 {
            step(&mut console);
            pictures.insert(hash(&pixels(&mut console)));
            heard.append(console.audio());
        }
        assert!(pictures.len() >= 4, "version {version} draws nothing");
        let loudest = heard.iter().map(|sample| sample.unsigned_abs()).max();
        assert!(loudest > Some(1000), "version {version} is silent");

        // Without the version, which is the present one now.
        let mut after = state(&mut console).split_off(16);
        after.extend(pixels(&mut console));
        after.extend(heard.into_iter().flat_map(i16::to_le_bytes));
        let after = hash(&after);
        let wanted = AFTERWARDS[version as usize - 1];
        assert!(after == wanted, "version {version}: now {after:#X}");
    }
}

/// Run once for a new version: `cargo test --release -p nostyra-dreamcast write_state --
/// --ignored`.
#[test]
#[ignore = "writes the fixture of the current version"]
fn write_state_of_this_version() {
    let mut console = console();
    // A sound chip that does everything at once. The program leaves it alone.
    console.bus.aica = random_machine(1);
    console.bus.aica.set_date(1_798_288_496, 0);
    // Into the heavier part.
    (0..270).for_each(|_| step(&mut console));
    for (number, card) in console.bus.maple.cards.iter_mut().enumerate() {
        for (at, byte) in card.data.iter_mut().enumerate() {
            *byte = mark(number, at);
        }
    }
    let clock = console.clock;
    assert!(console.bus.maple.motors[1].set(SHAKES, clock));
    let bus = &mut console.bus;
    for (at, byte) in bus.own_cache.iter_mut().enumerate() {
        *byte = mark(4, at);
    }
    // The program shows a whole picture every time, so it leaves no other halves.
    let vram = &mut bus.pvr.vram;
    for (at, byte) in vram.halves.begin(0x20_0000).iter_mut().enumerate() {
        *byte = mark(5, at / 40);
    }
    vram.halves.end(&vram.data, 2560, 1280, 0..240);
    bus.drive.discs.current = 1;
    assert_ne!(bus.request_drive(PLAY_TRACKS, [2, 2, 15, 0]), 0);
    bus.serve_drive();
    while console.bus.drive.progress == progress::RUNNING {
        step(&mut console);
    }
    assert_eq!(console.bus.drive_status(), 3, "no music");
    step(&mut console);

    let path = fixture(VERSION);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create_new(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    std::io::Write::write_all(&mut file, &state(&mut console)).unwrap();
    file.finish().unwrap();
}
