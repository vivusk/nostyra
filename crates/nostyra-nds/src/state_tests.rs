//! States have to go on exactly as the console did, and damaged ones must do no harm.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{Input, Machine, Outputs, SavedState, StateCodec};

use crate::console::Console;
use crate::memory::MAIN_SIZE;

/// Self-written: figures, translucent squares, streamed textures; see `test-assets/roms`.
pub const LOAD_ROM: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test-load.nds");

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

pub fn run(console: &mut Console, frames: u32, video: bool) {
    for _ in 0..frames {
        console.step(&Input::NONE, Outputs { video, audio: true });
    }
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

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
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
        run(&mut original, 5, true);
        run(&mut copy, 5, true);
        assert!(original.picture == copy.picture, "after {frames} frames");
        assert!(state(&mut original) == state(&mut copy));
    }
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

/// Another number means that the emulation does something else than before: change it only if
/// that was the aim.
#[test]
fn the_load_program_always_does_the_same() {
    let mut console = Console::start(LOAD_ROM).unwrap();
    let hashes = [60, 540, 520].map(|frames| {
        run(&mut console, frames, true);
        let picture: Vec<u8> = console
            .picture
            .iter()
            .flat_map(|pixel| pixel.to_le_bytes())
            .collect();
        [hash(&state(&mut console)), hash(&picture)]
    });
    assert!(hashes == EXPECTED, "now {hashes:#X?}");
}

const EXPECTED: [[u64; 2]; 3] = [
    [0xCDAE_AC80_66B7_2494, 0xFF7A_FE60_7EBF_8EB8],
    [0x8D88_F1DF_20D1_51F6, 0x949B_6DC3_1B31_A904],
    [0x148F_B7BA_74CC_3E06, 0xBD63_2871_4266_79A6],
];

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

#[test]
fn every_field_is_measured() {
    let mut console = Console::start(LOAD_ROM).unwrap();
    let mut codec = StateCodec::describe(crate::save_state::VERSION);
    console.sync_state(&mut codec, 0);
    assert_eq!(codec.position() + 16, console.state_size());
}
