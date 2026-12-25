//! States have to go on exactly as the console did, and damaged ones must do no harm.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{Input, Machine, Outputs, SavedState, StateCodec};

use crate::console::{Console, ARM7, ARM9};
use crate::machine_tests::quiet;
use crate::memory::MAIN_SIZE;
use crate::vram::Vram;

/// Self-written: figures, translucent squares, streamed textures; see `test-assets/roms`.
pub const LOAD_ROM: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test-load.nds");

/// The same with sound and all that the 3D hardware can do.
pub const EFFECTS_ROM: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test-effects.nds");

pub const SAVE_ROM: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test-save.nds");

/// xorshift64*
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }
}

pub fn state(console: &mut Console) -> Vec<u8> {
    let mut buffer = vec![0; console.state_size()];
    assert!(console.save_state(&mut buffer));
    buffer
}

/// Gives what was heard.
pub fn run(console: &mut Console, frames: u32, video: bool) -> Vec<i16> {
    let mut heard = Vec::new();
    for _ in 0..frames {
        console.step(&Input::NONE, Outputs { video, audio: true });
        heard.append(&mut console.audio);
    }
    heard
}

/// Both processors run through random opcodes, which do everything that no game does.
pub fn noisy_console(seed: u64) -> Console {
    let mut console = Console::start(LOAD_ROM).unwrap();
    run(&mut console, 3, false);
    let mut random = Random(seed + 1);
    for bytes in console.memory.bytes[..MAIN_SIZE].as_chunks_mut::<4>().0 {
        // Often a condition that holds.
        let word = random.next();
        let word = if seed & 1 != 0 {
            word
        } else {
            word >> 4 | 0xE000_0000
        };
        *bytes = word.to_le_bytes();
    }
    for core in &mut console.cores {
        core.pc = 0x0200_0000 + (random.next() & 0x3F_FFFC);
        core.code.clear();
        core.cpu.thumb = seed & 2 != 0;
        for register in &mut core.cpu.r {
            // Near memory and registers.
            *register = (2 + random.next() % 5) << 24 | random.next() & 0xF_FFFF;
        }
    }
    console
}

pub fn hash(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    })
}

#[test]
fn a_loaded_state_goes_on_like_the_original() {
    for frames in [40, 530] {
        let mut original = Console::start(LOAD_ROM).unwrap();
        run(&mut original, frames, false);
        let saved = state(&mut original);
        let mut copy = Console::start(LOAD_ROM).unwrap();
        assert!(copy.load_state(&saved));
        assert!(state(&mut copy) == saved, "loading changes something");
        // Not a sample is missing or different: nothing clicks.
        let heard = run(&mut original, 5, true);
        assert!(heard == run(&mut copy, 5, true), "after {frames} frames");
        assert!(original.picture == copy.picture, "after {frames} frames");
        assert!(state(&mut original) == state(&mut copy));
    }
}

/// Rewind, run-ahead and online play load states all the time.
#[test]
fn loading_in_every_frame_changes_nothing() {
    for rom in [LOAD_ROM, EFFECTS_ROM] {
        let mut whole = Console::start(rom).unwrap();
        let mut pair = [Console::start(rom).unwrap(), Console::start(rom).unwrap()];
        for frame in 0..400 {
            let heard = run(&mut whole, 1, true);
            assert!(heard == run(&mut pair[0], 1, true), "sound, {frame}");
            assert!(whole.picture == pair[0].picture, "picture, {frame}");
            let saved = state(&mut pair[0]);
            assert!(saved == state(&mut whole), "state, {frame}");
            // One that has done something else meanwhile goes on.
            assert!(pair[1].load_state(&saved));
            assert!(saved == state(&mut pair[1]), "loading, {frame}");
            run(&mut pair[0], frame % 3, frame % 2 == 0);
            pair.swap(0, 1);
        }
    }
}

/// The ARM7 looks at its devices all the time, and so is ahead of the ARM9 at times and
/// behind it at others.
#[test]
fn states_keep_the_times_of_both_processors() {
    for seed in 0..12 {
        let mut console = noisy_console(2 * seed);
        let mut copy = Console::start(LOAD_ROM).unwrap();
        for frame in 0..20 {
            run(&mut console, 1, false);
            let saved = state(&mut console);
            assert!(copy.load_state(&saved));
            let again = state(&mut copy);
            let first = again.iter().zip(&saved).position(|(a, b)| a != b);
            assert!(first.is_none(), "seed {seed}, frame {frame}: {first:?}");
        }
    }
}

/// Timers that stood still for longer than 2^32 cycles, 64 seconds.
#[test]
fn states_after_more_than_a_minute() {
    let mut console = quiet();
    console.timers[0].write(1, 0x0080_1234, !0, 5);
    console.timers[0].write(1, 0, !0, 700);
    run(&mut console, 4000, false);
    let saved = state(&mut console);
    let mut copy = Console::start(LOAD_ROM).unwrap();
    assert!(copy.load_state(&saved));
    assert!(state(&mut copy) == saved);
}

/// Fast forward leaves out pictures; online play compares states.
#[test]
fn skipping_pictures_changes_nothing_else() {
    let mut drawn = Console::start(LOAD_ROM).unwrap();
    let mut skipped = Console::start(LOAD_ROM).unwrap();
    for part in 0..6 {
        run(&mut drawn, 100, true);
        run(&mut skipped, 99, false);
        run(&mut skipped, 1, true);
        assert!(state(&mut drawn) == state(&mut skipped), "part {part}");
        assert!(drawn.picture == skipped.picture, "part {part}");
    }
}

/// Pictures that the program reads back have to be drawn even if nobody sees them.
#[test]
fn captured_pictures_are_the_same_without_an_audience() {
    let mut drawn = Console::start(LOAD_ROM).unwrap();
    let mut skipped = Console::start(LOAD_ROM).unwrap();
    // Sources A, B and both, into bank D.
    for source in 0..3u32 {
        for (console, video) in [(&mut drawn, true), (&mut skipped, false)] {
            run(console, 60, video);
            // Bank D as plain memory, where the picture goes.
            console.write_io(ARM9, 0x0400_0240, 0x80 << 24, 0xFF << 24, 0);
            let capture = 1 << 31 | source << 29 | 3 << 20 | 3 << 16 | 8 << 8 | 8;
            console.write_io(ARM9, 0x0400_0064, capture, !0, 0);
            run(console, 2, video);
        }
        let bank = |console: &Console| {
            let first = Vram::place(3, 0);
            console.memory.bytes[first..first + 256 * 192 * 2].to_vec()
        };
        assert!(
            bank(&drawn).iter().any(|&byte| byte != 0),
            "source {source}"
        );
        assert!(state(&mut drawn) == state(&mut skipped), "source {source}");
    }
}

/// The program counts its starts in the card's memory.
#[test]
fn a_game_finds_what_it_saved() {
    let mut console = Console::start(SAVE_ROM).unwrap();
    run(&mut console, 60, false);
    let saved = console.card.backup.memory().to_vec();
    assert_eq!((saved.len(), saved[1]), (8 << 10, 0xA5));
    let mut again = Console::start(SAVE_ROM).unwrap();
    again.card.backup.memory()[..saved.len()].copy_from_slice(&saved);
    run(&mut again, 60, false);
    assert_eq!(again.card.backup.memory()[0], saved[0].wrapping_add(1));
}

/// Runs some times some frames, and gives numbers for the state, the picture and the sound
/// after each time.
fn numbers<const N: usize>(rom: &[u8], frames: [u32; N]) -> [[u64; 3]; N] {
    let mut console = Console::start(rom).unwrap();
    frames.map(|frames| {
        let heard = run(&mut console, frames, true);
        [
            hash(state(&mut console)),
            hash(console.picture.iter().flat_map(|pixel| pixel.to_le_bytes())),
            hash(heard.into_iter().flat_map(i16::to_le_bytes)),
        ]
    })
}

/// Another number means that the emulation does something else than before: change it only if
/// that was the aim.
#[test]
fn the_load_program_always_does_the_same() {
    let now = numbers(LOAD_ROM, [60, 540, 520]);
    let expected = [
        [
            0x41A4_55D8_A1B9_A722,
            0xFF7A_FE60_7EBF_8EB8,
            0x4DF5_6D43_B8CF_6695,
        ],
        [
            0x8A33_07C4_0DB8_2D1D,
            0x949B_6DC3_1B31_A904,
            0xEA8E_88C9_8089_B435,
        ],
        [
            0xB1FA_5D59_5196_321D,
            0xBD63_2871_4266_79A6,
            0xA74B_84FC_442F_54A5,
        ],
    ];
    assert!(now == expected, "now {now:#X?}");
}

#[test]
fn the_effects_program_always_does_the_same() {
    // Sound, then also shadows, fog and edges, then in front of a picture.
    let now = numbers(EFFECTS_ROM, [100, 260, 1040]);
    let expected = [
        [
            0x853E_6883_A627_42B2,
            0x1398_A107_810B_A8F3,
            0x86A2_F0BD_6F3D_65F9,
        ],
        [
            0x07E5_8F87_5F84_617C,
            0x02EF_301C_7629_D638,
            0xD1BB_C512_82C6_94B9,
        ],
        [
            0xECD2_B5A4_7F4B_4B87,
            0xA0FA_3348_30DF_0B0A,
            0x444E_89E0_5647_8059,
        ],
    ];
    assert!(now == expected, "now {now:#X?}");
}

#[test]
fn random_programs_do_no_harm() {
    for seed in 0..24 {
        let mut console = noisy_console(seed);
        run(&mut console, 4, true);
        let saved = state(&mut console);
        run(&mut console, 2, true);
        let mut copy = Console::start(LOAD_ROM).unwrap();
        assert!(copy.load_state(&saved));
        run(&mut copy, 2, true);
        let (a, b) = (state(&mut console), state(&mut copy));
        let first = a.iter().zip(&b).position(|(a, b)| a != b);
        assert!(first.is_none(), "seed {seed}: byte {first:?}");
    }
}

#[test]
fn damaged_states_do_no_harm() {
    let mut console = Console::start(LOAD_ROM).unwrap();
    run(&mut console, 530, false);
    let good = state(&mut console);
    // Behind the large blocks of memory, where the registers are.
    let registers = 16 + crate::memory::USED;
    for seed in 0..60 {
        let mut random = Random(seed + 1);
        let mut bad = good.clone();
        for _ in 0..400 {
            let at = registers + random.next() as usize % (bad.len() - registers);
            bad[at] = random.next() as u8;
        }
        // The small parts lie at the end and at the beginning.
        for at in (registers..registers + 2000).chain(good.len() - 1500..good.len()) {
            if random.next().is_multiple_of(24) {
                bad[at] = random.next() as u8;
            }
        }
        if console.load_state(&bad) {
            run(&mut console, 3, true);
        }
    }
    assert!(console.load_state(&good));
    assert!(!console.load_state(&good[..good.len() - 1]));
}

/// Loads what a damaged file may hold, and goes on for some frames.
fn survives(damage: impl FnOnce(&mut Console)) {
    let mut console = Console::start(LOAD_ROM).unwrap();
    damage(&mut console);
    let saved = state(&mut console);
    let mut copy = Console::start(LOAD_ROM).unwrap();
    assert!(copy.load_state(&saved));
    let start = std::time::Instant::now();
    run(&mut copy, 3, true);
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn damaged_values_that_once_did_harm() {
    survives(|console| {
        console.write_io(ARM7, 0x0400_0500, 0x807F, 0xFFFF, 0);
        console.sound.bias = 0x0200_0200;
    });
    survives(|console| {
        let channel = &mut console.dma[ARM7].channels[0];
        (channel.control, channel.left) = (1 << 31 | 1 << 28 | 1 << 26, u32::MAX);
    });
    survives(|console| console.cores[ARM9].clock = u64::MAX);
    survives(|console| {
        console
            .cores
            .iter_mut()
            .for_each(|core| core.clock = u64::MAX)
    });
    survives(|console| console.video.line_start = u64::MAX);
}

#[test]
fn every_field_is_measured() {
    let mut console = Console::start(LOAD_ROM).unwrap();
    let mut codec = StateCodec::describe(crate::save_state::VERSION);
    let battery = console.battery_ram_size();
    console.sync_state(&mut codec, battery);
    assert_eq!(codec.position() + 16, console.state_size());
}
