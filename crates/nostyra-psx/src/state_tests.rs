//! States have to go on exactly as the console did, and damaged ones must do no harm.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{SavedState, StateCodec};

use crate::cdrom_tests::Bench;
use crate::console::Console;
use crate::save_state::VERSION;
use crate::sound_tests::{flat_block, prepare, write};
use crate::test_programs::{console_with_discs, for_each_seed, noisy_console, state, stir, Random};

/// What each version saves. Only add rows: a changed one means that states made by a release
/// can no longer be read. New or changed fields belong behind `since` with a new `VERSION`.
const LAYOUTS: [u64; VERSION as usize] = [0x72C6_947A_27AF_4402];

#[test]
fn released_state_layouts_never_change() {
    let layouts: Vec<u64> = (1..=VERSION)
        .map(|version| {
            let mut codec = StateCodec::describe(version);
            Console::new(false).sync_state(&mut codec, 0);
            codec.fingerprint()
        })
        .collect();
    assert!(layouts == LAYOUTS, "now {layouts:#X?}");
}

#[test]
fn states_of_newer_cores_are_refused() {
    let mut console = Console::new(false);
    let mut saved = state(&mut console);
    for version in [0, VERSION + 1, u32::MAX] {
        saved[8..12].copy_from_slice(&version.to_le_bytes());
        assert!(!console.load_state(&saved));
    }
}

fn fixture(version: u32) -> std::path::PathBuf {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/states/nostyra_psx"
    );
    std::path::Path::new(folder).join(format!("v{version}.state.gz"))
}

const COUNT: u32 = 0x8002_0000;
/// Fills the screen with one color after the other, and counts.
const COLORS: [u32; 16] = [
    0x3C08_1F80, // lui t0, 0x1F80
    0x3C0A_0200, // lui t2, 0x0200
    0x3C0B_00F0, // lui t3, 0x00F0
    0x356B_0140, // ori t3, 0x0140
    0x3C0C_8002, // lui t4, 0x8002
    0x2529_0123, // addiu t1, 0x0123
    0xAD8D_0000, // sw t5, 0(t4)
    0x012A_7025, // or t6, t1, t2
    0xAD0E_1810, // sw t6, 0x1810(t0)
    0xAD00_1810, // sw zero, 0x1810(t0)
    0xAD0B_1810, // sw t3, 0x1810(t0)
    0x240F_7000, // addiu t7, zero, 0x7000
    0x15E0_FFFF, // bne t7, zero, -1
    0x25EF_FFFF, // addiu t7, -1
    0x1000_FFF6, // b -10
    0x25AD_0001, // addiu t5, 1
];

/// Real files, written by each version with a song, a voice and a program under way.
#[test]
fn states_written_by_every_version_go_on() {
    for version in 1..=VERSION {
        let file = std::fs::File::open(fixture(version)).unwrap();
        let mut saved = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut saved).unwrap();
        assert_eq!(saved[8..12], version.to_le_bytes());
        let mut console = console_with_discs(false);
        assert!(console.load_state(&saved), "version {version}");
        assert_eq!(console.discs.index(), 1);
        for (port, mark) in console.ports.iter().zip([0x41, 0x42]) {
            assert_eq!(port.card.data[0x2000..0x2002], [mark, 0xA5]);
        }
        let mut show = || {
            console.audio.clear();
            let count = console.memory.word(COUNT);
            let mut colors = std::collections::HashSet::new();
            for _ in 0..10 {
                console.run_frame();
                colors.insert(console.vram()[0]);
            }
            assert!(
                console.memory.word(COUNT) > count,
                "version {version} stands still"
            );
            assert!(colors.len() > 1, "version {version} draws nothing");
            let loudest = |side| {
                let samples = console.audio.iter().skip(side).step_by(2);
                samples.map(|sample| sample.unsigned_abs()).max()
            };
            [loudest(0), loudest(1)]
        };
        let [left, right] = show();
        // The song is on both sides, the voice only on the left.
        assert!(right > Some(1000), "version {version} lost its song");
        assert!(left > right, "version {version} lost its voice");
    }
}

/// Run once for a new version: `cargo test -p nostyra-psx write_state -- --ignored`.
#[test]
#[ignore = "writes the fixture of the current version"]
fn write_state_of_this_version() {
    let mut bench = Bench::new();
    let console = &mut bench.console;
    assert!(console.discs.select(1));
    for (port, mark) in console.ports.iter_mut().zip([0x41, 0x42]) {
        port.card.data[0x2000..0x2002].copy_from_slice(&[mark, 0xA5]);
    }
    for (i, &opcode) in COLORS.iter().enumerate() {
        console.poke32(0x8001_0000 + 4 * i as u32, opcode);
    }
    console.write_cop0(12, 0);
    console.cpu.pc = 0x8001_0000;
    let now = console.clock;
    console.write_gpu([0xE300_0000, 0xE407_FFFF], now);
    // A square wave that goes on forever, on the left.
    flat_block(console, 0x2000, 4, 0, 5);
    flat_block(console, 0x2010, 3, 0, 0xB);
    prepare(console, 0, 0x2000);
    write(console, 2, 0);
    write(console, 0x188, 1);
    write(console, 0x1AA, 0xC001);
    bench.command(0xE, &[0]);
    bench.command(3, &[2]);
    let mut console = bench.console;
    let right = |console: &Console| console.audio.iter().skip(1).step_by(2).any(|&s| s != 0);
    while !right(&console) {
        console.audio.clear();
        console.run_frame();
    }
    let path = fixture(VERSION);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create_new(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    std::io::Write::write_all(&mut file, &state(&mut console)).unwrap();
    file.finish().unwrap();
}

#[test]
fn a_loaded_state_goes_on_as_the_console_did() {
    for_each_seed(|seed| {
        let mut console = noisy_console(seed);
        for frame in 0..seed % 5 {
            console.run_frame();
            stir(&mut console, &mut Random(frame));
        }
        let saved = state(&mut console);
        let mut other = noisy_console(seed + 1);
        // Whatever it did before.
        other.run_frame();
        assert!(other.load_state(&saved), "seed {seed}");
        assert!(state(&mut other) == saved, "seed {seed}: not the same");
        for frame in 0..6 {
            for console in [&mut console, &mut other] {
                stir(console, &mut Random(frame));
                console.run_frame();
            }
            assert!(
                state(&mut console) == state(&mut other),
                "seed {seed}, frame {frame}"
            );
        }
    });
}

/// A program that sends the GPU too much is held up, and the devices fall behind for as
/// long. This is no damage that loading has to repair.
#[test]
fn devices_that_lag_behind_are_not_repaired() {
    for source in [0, 1] {
        let mut console = Console::new(false);
        for _ in 0..5 {
            console.run_frame();
        }
        // Timers that stand still during blanks.
        let now = console.clock;
        console.write_io(0x1F80_1104 + 0x10 * source, 1, 4, now);
        console.clock += 1 << 21;
        let saved = state(&mut console);
        assert!(console.load_state(&saved));
        assert!(state(&mut console) == saved, "timer {source}");
    }
}

#[test]
fn damaged_states_do_no_harm() {
    for_each_seed(|seed| {
        let mut random = Random(seed * 99 + 1);
        let mut console = noisy_console(seed);
        for _ in 0..random.below(3) {
            console.run_frame();
        }
        let saved = state(&mut console);
        let small = saved.len() - 0x20_0000;
        for _ in 0..6 {
            let mut damaged = saved.clone();
            for _ in 0..1 + random.below(12) {
                let place = saved.len() - 1 - random.below(small as u32) as usize;
                damaged[place] = [0, 0xFF, 0x80, random.next() as u8][random.below(4) as usize];
            }
            if console.load_state(&damaged) {
                for frame in 0..3 {
                    console.run_frame();
                    stir(&mut console, &mut Random(frame));
                }
                // What came of it is a state like any other.
                let after = state(&mut console);
                assert!(console.load_state(&after));
                assert!(state(&mut console) == after, "seed {seed}: changed");
            }
        }
        assert!(!console.load_state(&saved[..saved.len() - 1]));
        assert!(console.load_state(&saved));
        assert!(state(&mut console) == saved, "seed {seed}");
    });
}
