//! The machine as a whole: the same on all computers and with any number of threads, and
//! nothing that a file contains makes it fall over.

#![allow(clippy::expect_used)]

mod random;

use std::path::PathBuf;

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_dreamcast_libretro::console::Console;
use random::{elf, hash, program, result, state, Random};

const ALL: Outputs = Outputs {
    video: true,
    audio: true,
};
const NOTHING: Outputs = Outputs {
    video: false,
    audio: false,
};

fn rom(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../test-assets/roms")
        .join(name)
}

fn load_program() -> Console {
    Console::open(&rom("nostyra-test-dc-load.elf")).expect("the program is there")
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
    let results: Vec<String> = (0..random::RESULTS)
        .map(|seed| format!("{:016x}", result(seed)))
        .collect();
    assert_eq!(
        results,
        include_str!("random/results.txt")
            .lines()
            .collect::<Vec<_>>()
    );
}

#[test]
fn threads_and_skipped_outputs_change_nothing() {
    let run = |threads: usize, outputs: Outputs| {
        let mut console = load_program();
        console.set_threads(threads);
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
    }
}

#[test]
fn states_of_other_games_and_regions_are_refused() {
    let mut console = load_program();
    let own = state(&mut console);
    let mut other = Console::open(&rom("nostyra-test-dc.elf")).expect("the program is there");
    assert!(!other.load_state(&own));
    console.region = b'E';
    assert!(!console.load_state(&own));
    console.region = b'U';
    assert!(console.load_state(&own));
}

#[test]
fn damaged_states_are_refused_or_run() {
    let mut console = load_program();
    run(&mut console, 12, ALL);
    let good = state(&mut console);
    assert!(!console.load_state(&good[..good.len() / 2]));
    assert!(!console.load_state(&[]));
    // Main and video memory cannot be wrong, but everything behind them.
    let memory = 24 << 20;
    let mut random = Random(77);
    for _ in rounds(60) {
        let mut damaged = good.clone();
        for _ in 0..1 + random.below(40) {
            let at = memory + random.below((good.len() - memory) as u32) as usize;
            damaged[at] = random.next() as u8;
        }
        if console.load_state(&damaged) {
            run(&mut console, 1, ALL);
        }
    }
    assert!(console.load_state(&good));
}

/// More rounds for a longer search: `NOISE=2000 cargo test ... noise`.
fn rounds(usual: u32) -> std::ops::Range<u32> {
    let wanted = std::env::var("NOISE")
        .ok()
        .and_then(|text| text.parse().ok());
    0..wanted.unwrap_or(usual)
}

/// An address where something may be, mostly registers of devices.
fn place(random: &mut Random) -> u32 {
    let any = random.next();
    match random.below(8) {
        0 | 1 => 0xA05F_8000 | any & 0x1FFC,
        2 | 3 => 0xA05F_6800 | any & 0x17FC,
        4 => 0xFF80_0000 | (any & 0x7F) << 16 | any >> 16 & 0x3C,
        5 => 0xA400_0000 | any & 0x1FF_FFFC,
        6 => 0xA070_0000 | any & 0x1_FFFC,
        _ => 0xE000_0000 | any & 0x3FF_FFFC,
    }
}

#[test]
fn programs_of_noise_do_no_harm() {
    for seed in rounds(8) {
        let mut random = Random(seed * 2 + 5);
        let bytes: Vec<u8> = (0..0x4000)
            .flat_map(|_| {
                let word = if random.below(3) == 0 {
                    place(&mut random)
                } else {
                    random.next()
                };
                word.to_le_bytes()
            })
            .collect();
        let mut console = Console::with_program(elf(0x8C01_0000, &bytes)).expect("an ELF file");
        run(&mut console, 2, ALL);
    }
}

#[test]
fn senseless_orders_to_the_devices_do_no_harm() {
    for seed in rounds(8) {
        let mut random = Random(seed * 2 + 1001);
        // R14 = data; for ever: R0 = address, R1 = value, store, load, PREF of the address.
        let mut code = vec![0xDE01_u16, 0xA003, 9, 9, 0x0000, 0x8C02, 9];
        while code.len() < 0x1000 {
            code.extend([0x60E6, 0x61E6, 0x2012, 0x6202, 0x0083]);
        }
        code.extend([0xAFFE, 9]);
        let mut bytes: Vec<u8> = code.iter().flat_map(|op| op.to_le_bytes()).collect();
        bytes.resize(0x1_0000, 0);
        for _ in 0..0x1000 {
            // Many registers want small numbers, or an address in main memory.
            let value = match random.below(4) {
                0 => random.next() & 0xFF,
                1 => 0x0C02_0000 | random.next() & 0xFFE0,
                2 => 1,
                _ => random.next(),
            };
            bytes.extend(place(&mut random).to_le_bytes());
            bytes.extend(value.to_le_bytes());
        }
        let mut console = Console::with_program(elf(0x8C01_0000, &bytes)).expect("an ELF file");
        run(&mut console, 4, ALL);
        let saved = state(&mut console);
        assert!(console.load_state(&saved));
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
        if i % 50 == 0 {
            if let Ok(mut console) = Console::with_program(damaged) {
                run(&mut console, 1, NOTHING);
            }
        } else {
            let _ = Console::with_program(damaged);
        }
    }
    assert!(Console::with_program(Vec::new()).is_err());
}
