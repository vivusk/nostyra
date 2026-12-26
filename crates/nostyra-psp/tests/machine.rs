//! The machine as a whole: the same on all computers and with any number of threads, and
//! nothing that a file contains makes it fall over.

#![allow(clippy::expect_used)]

mod random;

use std::path::PathBuf;

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_psp_libretro::console::Console;
use random::{elf, hash, program, result, state, Random};

const ALL: Outputs = Outputs {
    video: true,
    audio: true,
};
const NOTHING: Outputs = Outputs {
    video: false,
    audio: false,
};

fn open(name: &str) -> Console {
    let roms = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-assets/roms");
    Console::open(&roms.join(name)).expect("the program is there")
}

/// The scene as heavy as a game.
fn load_program() -> Console {
    open("nostyra-test-psp-load.elf")
}

fn run(console: &mut Console, frames: u32, outputs: Outputs) {
    for _ in 0..frames {
        console.step(&Input::NONE, outputs);
    }
}

/// These numbers came from a Mac with ARM. All computers must find the same; what
/// WebAssembly finds is compared by examples/web/harness.mjs.
#[test]
fn random_programs_and_pictures_end_alike_on_all_computers() {
    for helpers in [0, 3] {
        let results: Vec<String> = (0..random::RESULTS)
            .map(|seed| format!("{:016x}", result(seed, helpers)))
            .collect();
        let expected: Vec<_> = include_str!("random/results.txt").lines().collect();
        assert_eq!(results, expected, "{helpers} helpers: {results:#?}");
    }
}

#[test]
fn other_random_pictures_are_the_same_with_threads() {
    for seed in rounds(20) {
        let seed = random::RESULTS + seed;
        assert_eq!(result(seed, 0), result(seed, 3), "seed {seed}");
    }
}

#[test]
fn threads_and_skipped_outputs_change_nothing() {
    let run = |helpers: usize, outputs: Outputs| {
        let mut console = load_program();
        console.set_threads(helpers);
        run(&mut console, 24, outputs);
        hash(&state(&mut console))
    };
    let expected = run(0, ALL);
    assert_eq!(run(3, ALL), expected);
    assert_eq!(run(0, NOTHING), expected);
    assert_eq!(run(2, NOTHING), expected);
}

#[test]
fn a_loaded_state_goes_on_like_the_machine_it_came_from() {
    let mut console = load_program();
    run(&mut console, 20, ALL);
    let early = state(&mut console);
    run(&mut console, 6, ALL);
    let expected = hash(&state(&mut console));
    let picture = console.picture.clone();
    // In a new machine, and in one that has gone on.
    let mut other = load_program();
    for console in [&mut other, &mut console] {
        assert!(console.load_state(&early));
        // Where they differ says more than all their bytes.
        let again = state(console);
        assert_eq!(again.len(), early.len());
        assert_eq!(again.iter().zip(&early).position(|(a, b)| a != b), None);
        run(console, 6, ALL);
        assert_eq!(hash(&state(console)), expected);
        assert!(console.picture == picture);
    }
}

#[test]
fn a_reset_is_like_a_new_start() {
    let mut console = load_program();
    run(&mut console, 12, ALL);
    let expected = hash(&state(&mut console));
    let start = console.kernel.start;
    Machine::reset(&mut console);
    // Only the clock on the wall has gone on.
    console.kernel.start = start;
    run(&mut console, 12, ALL);
    assert_eq!(hash(&state(&mut console)), expected);
}

#[test]
fn states_of_other_games_are_refused() {
    let mut console = load_program();
    let own = state(&mut console);
    assert!(!open("nostyra-test-psp.elf").load_state(&own));
    assert!(console.load_state(&own));
}

/// More rounds for a longer search: `NOISE=2000 cargo test ... `.
fn rounds(usual: u32) -> std::ops::Range<u32> {
    let wanted = std::env::var("NOISE")
        .ok()
        .and_then(|text| text.parse().ok());
    0..wanted.unwrap_or(usual)
}

#[test]
fn damaged_states_are_refused_or_run() {
    let mut console = load_program();
    run(&mut console, 12, ALL);
    let good = state(&mut console);
    assert!(!console.load_state(&good[..good.len() / 2]));
    assert!(!console.load_state(&[]));
    // Main memory cannot be wrong, but everything behind it.
    let memory = 32 << 20;
    // Most of that are pictures. The system and the processor come first.
    let system = 0x6_0000;
    let mut random = Random(77);
    let mut loaded = 0;
    for _ in rounds(40) {
        let mut damaged = good.clone();
        for _ in 0..1 + random.below(60) {
            let behind = if random.below(3) == 0 {
                good.len() - memory
            } else {
                system
            };
            damaged[memory + random.below(behind as u32) as usize] = random.next() as u8;
        }
        if console.load_state(&damaged) {
            loaded += 1;
            run(&mut console, 2, ALL);
        }
    }
    assert!(loaded > 0);
    assert!(console.load_state(&good));
}

#[test]
fn programs_of_noise_do_no_harm() {
    for seed in rounds(8) {
        let mut random = Random(u64::from(seed) * 2 + 5);
        let code: Vec<u32> = (0..0x2000).map(|_| random.next()).collect();
        let mut console = Console::with_program(elf(&code)).expect("an ELF file");
        run(&mut console, 2, ALL);
    }
}

#[test]
fn damaged_programs_are_refused_or_run() {
    let good = program(1);
    let mut random = Random(9);
    for i in 0..200 {
        let mut damaged = good.clone();
        for _ in 0..4 {
            damaged[random.below(84) as usize] = random.next() as u8;
        }
        damaged.truncate(if i % 4 == 0 { 100 } else { good.len() });
        if let Ok(mut console) = Console::with_program(damaged) {
            if i % 50 == 0 {
                run(&mut console, 1, NOTHING);
            }
        }
    }
    assert!(Console::with_program(Vec::new()).is_err());
    let encrypted = Console::with_program(b"~PSP and more".to_vec());
    assert!(encrypted.is_err_and(|text| text.contains("encrypted")));
}
