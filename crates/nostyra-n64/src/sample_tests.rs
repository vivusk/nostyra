//! Real states, one written by each version with every part of the console at work: later
//! versions have to read them and go on.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use std::collections::HashSet;

use nostyra_core_kit::{Input, Machine, Outputs, SavedState, StateCodec, StateItem};

use crate::console::{Console, Event};
use crate::paks::Plugged;
use crate::save_state::VERSION;
use crate::saves::DOMAIN;
use crate::state_tests::{run, state, LOAD};

/// What each version saves. Once a version is released its row stays: a changed one means that
/// states of players can no longer be read.
const LAYOUTS: [u64; VERSION as usize] = [0x7291_8396_1C95_47D3];

/// What a state, the picture and the sound come to, twelve frames after the file of each version
/// was loaded. Another number means that the emulation does something else than before: change
/// it only if that was the aim. The files themselves never change.
const AFTERWARDS: [u64; VERSION as usize] = [0x78C9_255B_033E_CB45];

/// Places of the program: pictures that it has drawn, and the lists for the RDP, which it goes
/// through in turn.
const COUNT: u32 = 0xF_0000;
const LISTS: u32 = 0x40_0000;
const LIST_SIZE: u32 = 0xD_0000;
/// Where the ninth part of the first list ends.
const END: u32 = 0x39_8020;
/// Memory that it leaves alone.
const FREE: u32 = 0x20_0000;

/// Where commands for the Flash go.
const COMMANDS: u32 = DOMAIN.start + 0x1_0000;

/// Marked places of the save, 128 bytes each: EEPROM, the first Controller Pak and a page of
/// the Flash, whose words are turned round.
const SAVED: [usize; 3] = [0x100, 0x800 + 0x4200, 0x2_8800 + 0x4100];

fn mark(at: usize) -> u8 {
    ((at as u32 + 1).wrapping_mul(0x9E37_79B1) >> 24) as u8
}

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    })
}

#[test]
fn released_state_layouts_never_change() {
    let layouts: Vec<u64> = (1..=VERSION)
        .map(|version| {
            let mut codec = StateCodec::describe(version);
            let mut console = Console::new(LOAD).unwrap();
            let battery = console.battery_ram_size();
            console.sync_state(&mut codec, battery);
            codec.fingerprint()
        })
        .collect();
    assert!(layouts == LAYOUTS, "now {layouts:#X?}");
}

fn fixture(version: u32) -> std::path::PathBuf {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/states/nostyra_n64"
    );
    std::path::Path::new(folder).join(format!("v{version}.state.gz"))
}

fn bytes(item: &mut impl StateItem) -> Vec<u8> {
    let mut size = StateCodec::measure(0, VERSION);
    size.item(item);
    let mut bytes = vec![0; size.position()];
    StateCodec::save(&mut bytes, 0, VERSION).item(item);
    bytes
}

/// Everything but RAM, by its name.
fn parts(console: &mut Console) -> [(&'static str, Vec<u8>); 12] {
    [
        ("CPU", bytes(&mut console.cpu)),
        ("caches", bytes(&mut console.caches)),
        ("RSP", bytes(&mut console.rsp)),
        ("RDP", bytes(&mut console.rdp)),
        ("VI", bytes(&mut console.vi)),
        ("AI", bytes(&mut console.ai)),
        ("PI", bytes(&mut console.pi)),
        ("SI", bytes(&mut console.si)),
        ("saves", bytes(&mut console.saves)),
        ("MI", bytes(&mut console.mi_mask)),
        ("RI", bytes(&mut console.ri)),
        ("times", bytes(&mut console.times)),
    ]
}

#[test]
fn states_written_by_every_version_go_on() {
    for version in 1..=VERSION {
        let file = std::fs::File::open(fixture(version)).unwrap();
        let mut saved = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut saved).unwrap();
        assert_eq!(saved[8..12], version.to_le_bytes());
        let mut console = Console::new(LOAD).unwrap();
        let fresh = parts(&mut console);
        assert!(console.load_state(&saved), "version {version}");
        if version == VERSION {
            assert!(state(&mut console) == saved, "something was changed");
        }
        for ((name, now), (_, fresh)) in parts(&mut console).into_iter().zip(fresh) {
            assert!(now != fresh, "version {version}: {name} as at power-on");
        }
        assert!(console.is_all_at_work(), "version {version}");
        for (at, place) in SAVED.into_iter().enumerate() {
            for n in 0..128 {
                let turned = if at == 2 { n ^ 3 } else { n };
                assert_eq!(console.saves.bytes[place + n], mark(place + turned));
            }
        }
        // The motor of the second controller turns, and a page waits to be written.
        assert!(console.rumble()[1][0] > 0, "version {version}");
        console.saves.write32(COMMANDS, 0xA500_0000);
        let page = 0x2_8800..0x2_8800 + 128;
        assert!(console.saves.bytes[page].iter().all(|&byte| byte == 0x3C));

        let count = console.ram.read32(COUNT);
        let (mut pictures, mut heard) = (HashSet::new(), Vec::new());
        for _ in 0..12 {
            console.run_frame(&Input::NONE, ALL);
            pictures.insert(hash(&pixels(&mut console)));
            heard.append(console.audio());
        }
        let drawn = console.ram.read32(COUNT) - count;
        assert!(drawn >= 5, "version {version}: {drawn} pictures");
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

const ALL: Outputs = Outputs {
    video: true,
    audio: true,
};

fn pixels(console: &mut Console) -> Vec<u8> {
    let picture = console.picture();
    picture
        .pixels
        .iter()
        .flat_map(|p| p.to_le_bytes())
        .collect()
}

impl Console {
    /// Both halves of the RCP are in the middle of something, and so are the copies.
    fn is_all_at_work(&mut self) -> bool {
        let now = self.clock;
        // Bit 5: the pipe is busy.
        let draws = self.read_dpc(3, now) & 1 << 5 != 0;
        let copies = self.pi.busy && self.si.read(6, 0) & 1 != 0;
        !self.rsp.is_halted() && draws && copies
    }
}

/// Gives what the program leaves alone something to do that is not over yet.
fn use_every_part(console: &mut Console) {
    for n in 0..128 {
        for place in &SAVED[..2] {
            console.saves.bytes[place + n] = mark(place + n);
        }
        console.ram.write8(FREE + n as u32, mark(SAVED[2] + n));
    }
    // Page 130 of the Flash, and what will be another page.
    for (command, page) in [(0xB400_0000, 0xA500_0000 | 130), (0xB400_0000, 0)] {
        console.saves.write32(COMMANDS, command);
        let ram = &console.ram;
        console.saves.copy_from_ram(DOMAIN.start, ram, FREE, 128);
        if page != 0 {
            console.saves.write32(COMMANDS, page);
        }
        (0..128).for_each(|n| console.ram.write8(FREE + n, 0x3C));
    }
    console.saves.write32(COMMANDS, 0xB400_0000);
    let paks = &mut console.si.paks;
    paks.first = Plugged::Memory;
    for (at, value) in [(0x8000, 0x80), (0xC000, 1)] {
        paks.write(1, at, &[value; 32], &mut console.saves);
    }

    let now = console.clock;
    // Slow memory for Flash, and a long copy from the cartridge.
    for (register, value) in [(9, 0x05), (10, 0x0C), (0, FREE), (1, 0x1000_1000)] {
        console.write_pi(register, value, now);
    }
    console.write_pi(3, 0xFFFF, now);
    // The buttons of the first controller are on their way.
    console.si.pif[..8].copy_from_slice(&[0xFF, 1, 4, 1, 0xFF, 0xFF, 0xFF, 0xFF]);
    console.si.pif[63] = 1;
    console.write_si(0, FREE + 0x2_0000, now);
    console.write_si(1, 0, now);
    console.ri[4] = 0x0006_3634;
    // The beginning of a list.
    let end = console.ram.read32(END) & 0xFF_FFFF;
    assert!((LISTS..LISTS + LIST_SIZE).contains(&end), "{end:X}");
    console.write_dpc(0, LISTS, now);
    console.write_dpc(1, end, now);
}

/// Run once for a new version: `cargo test -p nostyra-n64 write_state -- --ignored`.
#[test]
#[ignore = "writes the fixture of the current version"]
fn write_state_of_this_version() {
    let mut console = Console::new(LOAD).unwrap();
    run(&mut console, 41, true, true);
    // The lists make the file large: of all but the first one only the beginning stays, and the
    // command at the very end, for which the program waits.
    let (lists, _) = console.ram.bytes[LISTS as usize..].as_chunks_mut::<{ LIST_SIZE as usize }>();
    for list in &mut lists[1..] {
        let end = list.iter().rposition(|&byte| byte != 0).unwrap() & !7;
        list[0x8000..end].fill(0);
    }
    // One field ends early, in the middle of the work of the RSP.
    console.times[Event::Field as usize] = console.clock + 400_000;
    console.next_event = 0;
    run(&mut console, 1, true, true);
    use_every_part(&mut console);
    assert!(console.is_all_at_work());

    let path = fixture(VERSION);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create_new(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    std::io::Write::write_all(&mut file, &state(&mut console)).unwrap();
    file.finish().unwrap();
}
