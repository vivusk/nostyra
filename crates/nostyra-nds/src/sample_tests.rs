//! Real states, one written by each version with every part of the console at work: later
//! versions have to read them and go on.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{Input, Machine, Outputs, SavedState, StateCodec, StateItem};

use crate::backup::{ENABLE_WRITES, PROGRAM, READ, WRITE_PAGE};
use crate::console::{Console, ARM7, ARM9};
use crate::memory::MAIN;
use crate::save_state::VERSION;
use crate::state_tests::{hash, run, state, EFFECTS_ROM};

/// What each version saves. Once a version is released its row stays: a changed one means that
/// states of players can no longer be read.
const LAYOUTS: [u64; VERSION as usize] = [0x62AB_7476_B43C_E475];

/// What a state, both screens and the sound come to, ten frames after the file of each version
/// was loaded. Another number means that the emulation does something else than before: change
/// it only if that was the aim. The files themselves never change.
const AFTERWARDS: [u64; VERSION as usize] = [0x5216_F12B_0496_4FB9];

/// Pictures that the program has drawn.
const COUNT: usize = MAIN + 0x3F_F000;

/// The save on the chip: all of its first pages, and one far behind them.
const SAVED: [std::ops::Range<usize>; 2] = [0..0x200, 0x7_FF00..0x8_0000];

fn mark(at: usize) -> u8 {
    ((at as u32 + 1).wrapping_mul(0x9E37_79B1) >> 24) as u8
}

#[test]
fn released_state_layouts_never_change() {
    let layouts: Vec<u64> = (1..=VERSION)
        .map(|version| {
            let mut codec = StateCodec::describe(version);
            let mut console = Console::start(EFFECTS_ROM).unwrap();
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
        "/../../test-assets/states/nostyra_nds"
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

/// Everything but the large memories, by its name.
fn parts(console: &mut Console) -> Vec<(&'static str, Vec<u8>)> {
    let [core9, core7] = &mut console.cores;
    let [dma9, dma7] = &mut console.dma;
    let [timers9, timers7] = &mut console.timers;
    vec![
        ("map", bytes(&mut console.memory.map)),
        ("ARM9", bytes(core9)),
        ("ARM7", bytes(core7)),
        ("video", bytes(&mut console.video)),
        ("DMA of the ARM9", bytes(dma9)),
        ("DMA of the ARM7", bytes(dma7)),
        ("timers of the ARM9", bytes(timers9)),
        ("timers of the ARM7", bytes(timers7)),
        ("messages", bytes(&mut console.ipc)),
        ("math", bytes(&mut console.math)),
        ("geometry", bytes(&mut console.gx)),
        ("3D registers", bytes(&mut console.raster.registers)),
        ("keys", bytes(&mut console.keys)),
        ("cursor", bytes(&mut console.cursor)),
        ("swapped screens", bytes(&mut console.swaps_screens)),
        ("key interrupts", bytes(&mut console.key_interrupt)),
        ("screens", bytes(&mut console.screens)),
        ("display FIFO", bytes(&mut console.fifo)),
        ("save chip", bytes(&mut console.card.backup)),
        ("card", bytes(&mut console.card.bus)),
        ("serial devices", bytes(&mut console.spi)),
        ("clock", bytes(&mut console.rtc)),
        ("sound", bytes(&mut console.sound)),
        ("kept registers", bytes(&mut console.kept)),
        ("CP15", bytes(&mut console.system)),
        ("radio", bytes(&mut console.radio)),
    ]
}

#[test]
fn states_written_by_every_version_go_on() {
    for version in 1..=VERSION {
        let file = std::fs::File::open(fixture(version)).unwrap();
        let mut saved = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut saved).unwrap();
        assert_eq!(saved[8..12], version.to_le_bytes());
        let mut console = Console::start(EFFECTS_ROM).unwrap();
        let fresh = parts(&mut console);
        assert!(console.load_state(&saved), "version {version}");
        if version == VERSION {
            assert!(state(&mut console) == saved, "something was changed");
        }
        for ((name, now), (_, fresh)) in parts(&mut console).into_iter().zip(fresh) {
            assert!(now != fresh, "version {version}: {name} as at power-on");
        }

        // The read of the save goes on where it was.
        for at in 0x103..0x110 {
            assert_eq!(serial(&mut console, 0, true), mark(at), "{at:X}");
        }
        let save = console.card.backup.memory();
        assert_eq!(save.len(), 0x8_0000);
        for at in SAVED.into_iter().flatten() {
            assert_eq!(save[at], mark(at), "version {version}, {at:X}");
        }

        let count = console.memory.word(COUNT);
        let mut pictures = std::collections::HashSet::new();
        let mut heard = Vec::new();
        for _ in 0..10 {
            heard.append(&mut run(&mut console, 1, true));
            let picture = console.picture.iter().flat_map(|pixel| pixel.to_le_bytes());
            pictures.insert(hash(picture));
        }
        let drawn = console.memory.word(COUNT) - count;
        assert!(drawn >= 5, "version {version}: {drawn} pictures");
        assert!(pictures.len() >= 5, "version {version} draws nothing");
        let loudest = heard.iter().map(|sample| sample.unsigned_abs()).max();
        assert!(loudest > Some(1000), "version {version} is silent");

        // Without the version, which is the present one now.
        let mut after = state(&mut console).split_off(16);
        after.extend(console.picture.iter().flat_map(|pixel| pixel.to_le_bytes()));
        after.extend(heard.into_iter().flat_map(i16::to_le_bytes));
        let after = hash(after);
        let wanted = AFTERWARDS[version as usize - 1];
        assert!(after == wanted, "version {version}: now {after:#X}");
    }
}

fn write(console: &mut Console, side: usize, registers: &[(u32, u32)]) {
    let now = console.cores[side].clock;
    for &(offset, value) in registers {
        console.write_io(side, 0x0400_0000 + offset, value, !0, now);
    }
}

/// Exchanges a byte with the save chip, which stays selected if there are more to come.
fn serial(console: &mut Console, value: u8, has_more: bool) -> u8 {
    let side = if console.owns_card(ARM9) { ARM9 } else { ARM7 };
    let control = 0xA000 | u32::from(has_more) << 6;
    write(console, side, &[(0x1A0, u32::from(value) << 16 | control)]);
    (console.read_card(side, 0x1A0, 0) >> 16) as u8
}

fn serial_command(console: &mut Console, command: &[u8]) {
    for (at, &byte) in command.iter().enumerate() {
        serial(console, byte, at + 1 < command.len());
    }
}

/// Gives what the program leaves alone something to do that is not over yet.
fn use_every_part(console: &mut Console) {
    // Flash of 512 KiB, written page by page, and a read that has only begun.
    for page in SAVED.into_iter().flat_map(|range| range.step_by(0x100)) {
        serial_command(console, &[ENABLE_WRITES]);
        let [_, address @ ..] = (page as u32).to_be_bytes();
        let data = (page..page + 0x100).map(mark);
        let command = if page == 0 { PROGRAM } else { WRITE_PAGE };
        let command: Vec<u8> = [command].into_iter().chain(address).chain(data).collect();
        serial_command(console, &command);
    }
    for byte in [READ, 0, 1, 0, 0, 0, 0] {
        serial(console, byte, true);
    }
    // A block of the card, which nobody has fetched yet.
    let side = if console.owns_card(ARM9) { ARM9 } else { ARM7 };
    let block = [(0x1A8, 0x0080_00B7), (0x1AC, 0), (0x1A4, 0xA118_0100)];
    write(console, side, &block);

    // A transfer that waits for the cartridge of the Game Boy Advance.
    write(console, ARM7, &[(0xD4, 0x0410_0010), (0xD8, 0x0238_0000)]);
    write(console, ARM7, &[(0xDC, 0xBE00_0001)]);
    // Slow timers, one of which counts the other.
    write(console, ARM9, &[(0x100, 0x00C3_1234), (0x104, 0x0084_4321)]);
    write(console, ARM9, &[(0x068, 0x1234_5678), (0x068, 0x3456_7ABC)]);
    write(console, ARM9, &[(0x130, 0x4003 << 16)]);
    write(console, ARM7, &[(0x304, 3)]);
    // The settings chip is being read.
    for byte in [0x03, 0x03, 0xFE, 0x00, 0x00] {
        write(console, ARM7, &[(0x1C0, byte << 16 | 0x8900)]);
    }
    // The clock hears a command: the status, half of it.
    for lines in [0x72, 0x76, 0x74, 0x76, 0x75, 0x77, 0x75, 0x77] {
        write(console, ARM7, &[(0x138, lines)]);
    }
    // The radio counts.
    let now = console.cores[ARM7].clock;
    for (at, value) in [(0x036, 0_u16), (0x0E8, 1), (0x08C, 100), (0x4000, 0x55AA)] {
        console.write_radio(0x0480_8000 + at, &value.to_le_bytes(), now);
    }
    // A player with a finger on the lower screen and the right stick, who has swapped both.
    let mut input = Input::NONE;
    input.pads[0] = 1 << 15 | 1;
    input.sticks[0] = [0, 0, 0x7FFF, 0x4000];
    let outputs = Outputs {
        video: true,
        audio: true,
    };
    console.step(&input, outputs);
    console.audio.clear();
}

/// Run once for a new version: `cargo test -p nostyra-nds write_state -- --ignored`.
#[test]
#[ignore = "writes the fixture of the current version"]
fn write_state_of_this_version() {
    let mut console = Console::start(EFFECTS_ROM).unwrap();
    // In the second scene: shadows, fog, edges and sound.
    run(&mut console, 300, true);
    use_every_part(&mut console);
    let path = fixture(VERSION);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create_new(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    std::io::Write::write_all(&mut file, &state(&mut console)).unwrap();
    file.finish().unwrap();
}
