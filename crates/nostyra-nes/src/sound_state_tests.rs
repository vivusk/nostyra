//! Loading a state must not be heard: run-ahead, rewind and netplay do it all the time.

use crate::cartridge::Cartridge;
use crate::console::Console;
use crate::fuzz_tests::{each_board, new_list, rom, state};
use crate::synth::Source;
use nostyra_core_kit::SavedState;

/// Every channel of the console plays.
const CONSOLE: &[(u16, u8)] = &[
    (0x4015, 0x0F),
    (0x4000, 0xBF),
    (0x4002, 0xFD),
    (0x4003, 0x00),
    (0x4004, 0x7A),
    (0x4006, 0x53),
    (0x4007, 0x01),
    (0x4008, 0xFF),
    (0x400A, 0x7B),
    (0x400B, 0x01),
    (0x400C, 0x36),
    (0x400E, 0x05),
    (0x400F, 0x00),
    // Samples again and again.
    (0x4010, 0x4E),
    (0x4011, 0x30),
    (0x4012, 0x00),
    (0x4013, 0x04),
    (0x4015, 0x1F),
];

/// Mappers with a sound chip, and what makes it play.
const CHIPS: &[(u16, &[(u16, u8)])] = &[
    (0, &[]),
    (
        5,
        &[
            (0x5015, 3),
            (0x5000, 0xBE),
            (0x5002, 0x85),
            (0x5003, 1),
            (0x5004, 0x7C),
            (0x5006, 0x31),
            (0x5007, 1),
            (0x5011, 0x99),
        ],
    ),
    (
        19,
        &[
            // A wave, then the last voice.
            (0xF800, 0x80),
            (0x4800, 0xF0),
            (0x4800, 0xC4),
            (0x4800, 0x1E),
            (0xF800, 0xF8),
            (0x4800, 0x43),
            (0x4800, 0),
            (0x4800, 0x25),
            (0x4800, 0),
            (0x4800, 0xF4),
            (0x4800, 0),
            (0x4800, 0),
            (0x4800, 0x0F),
        ],
    ),
    (
        24,
        &[
            (0x9000, 0x3F),
            (0x9001, 0x77),
            (0x9002, 0x81),
            (0xA000, 0x6C),
            (0xA001, 0x31),
            (0xA002, 0x82),
            (0xB000, 0x2A),
            (0xB001, 0x55),
            (0xB002, 0x81),
        ],
    ),
    (
        69,
        &[
            (0xC000, 0),
            (0xE000, 0x37),
            (0xC000, 7),
            (0xE000, 0x2E),
            (0xC000, 8),
            (0xE000, 0x0F),
            (0xC000, 9),
            (0xE000, 0x0C),
        ],
    ),
    (
        85,
        &[
            (0x9010, 0x30),
            (0x9030, 0x30),
            (0x9010, 0x10),
            (0x9030, 0x80),
            (0x9010, 0x20),
            (0x9030, 0x18),
        ],
    ),
];

/// Plays them with a program that writes everything once and then waits.
fn play(mapper: u16, writes: &[(u16, u8)]) -> Console {
    let mut console =
        Console::new(&Cartridge::parse(&rom(mapper, 0, true), None).unwrap()).unwrap();
    let mut program = Vec::new();
    for &(address, value) in CONSOLE.iter().chain(writes) {
        let [low, high] = address.to_le_bytes();
        program.extend([0xA9, value, 0x8D, low, high]);
        // The VRC7 does not care, the others must not be too quick for it either.
        program.extend([0xEA; 2]);
    }
    let [low, high] = (0x400 + program.len() as u16).to_le_bytes();
    program.extend([0x4C, low, high]);
    console.work_ram()[0x400..][..program.len()].copy_from_slice(&program);
    console.work_ram()[0x300..0x303].copy_from_slice(&[0x4C, 0x00, 0x04]);
    console
}

fn run(console: &mut Console, muted: bool) {
    console.set_muted(muted);
    console.run_frame(!muted);
}

/// What a frontend may do between two frames that are heard.
#[derive(Clone, Copy, Debug)]
enum Between {
    SaveAndLoad,
    /// Run-ahead: silent frames, then back.
    Ahead(usize),
    /// Netplay: back by some frames, which are then run again silently.
    Back(usize),
}

fn after_frame(console: &mut Console, between: Between, states: &mut Vec<Vec<u8>>) {
    let now = state(console);
    match between {
        Between::SaveAndLoad => assert!(console.load_state(&now)),
        Between::Ahead(frames) => {
            for _ in 0..frames {
                run(console, true);
            }
            assert!(console.load_state(&now));
        }
        Between::Back(frames) => {
            states.push(now);
            if let Some(from) = states.len().checked_sub(frames + 1) {
                assert!(console.load_state(&states[from]));
                for _ in 0..frames {
                    run(console, true);
                }
            }
        }
    }
}

const WAYS: [Between; 5] = [
    Between::SaveAndLoad,
    Between::Ahead(1),
    Between::Ahead(3),
    Between::Back(1),
    Between::Back(4),
];

fn first_difference(plain: &[i16], other: &[i16]) -> Option<usize> {
    assert_eq!(plain.len(), other.len());
    plain.iter().zip(other).position(|(a, b)| a != b)
}

#[test]
fn loading_states_is_not_heard() {
    for &(mapper, writes) in CHIPS {
        let mut plain = play(mapper, writes);
        let mut chip = false;
        for _ in 0..40 {
            run(&mut plain, false);
            chip |= plain.bus.apu.synth.level_of(Source::Expansion) != 0;
        }
        assert_eq!(chip, mapper != 0, "mapper {mapper} plays");
        let plain = std::mem::take(plain.audio());
        for between in WAYS {
            let (mut console, mut states) = (play(mapper, writes), Vec::new());
            for _ in 0..40 {
                run(&mut console, false);
                after_frame(&mut console, between, &mut states);
            }
            let first = first_difference(&plain, console.audio());
            assert_eq!(first, None, "mapper {mapper}, {between:?}: sample");
        }
    }
}

#[test]
fn loading_states_is_not_heard_with_random_programs() {
    each_board(|name, file, random| {
        let between = WAYS[(random.next() >> 7) as usize % 3];
        let mut consoles = [0; 2].map(|_| crate::fuzz_tests::console(file));
        for frame in 0..10 {
            let [plain, other] = &mut consoles;
            new_list(&mut [&mut *plain, &mut *other], random);
            run(plain, false);
            run(other, false);
            // Not back: these frames would need their own lists again.
            after_frame(other, between, &mut Vec::new());
            let first = first_difference(plain.audio(), other.audio());
            assert_eq!(first, None, "{name}, {between:?}, frame {frame}: sample");
        }
    });
}

/// A jump to another moment, even a broken one, fades like any other step.
#[test]
fn a_state_of_another_moment_leaves_nothing_behind() {
    for &(mapper, writes) in CHIPS {
        let frames = |console: &mut Console, count: usize| {
            console.audio().clear();
            for _ in 0..count {
                run(console, false);
            }
            std::mem::take(console.audio())
        };
        let mut console = play(mapper, writes);
        let start = state(&mut console);
        frames(&mut console, 20);
        let good = state(&mut console);
        let plain = frames(&mut console, 90);
        let mut broken = good.clone();
        let chips = broken.len() - 300;
        broken[chips..].fill(0x5A);
        let peak = |samples: &[i16]| samples.iter().map(|s| i32::from(*s).abs()).max().unwrap();
        for other in [&start, &broken] {
            let mut console = play(mapper, writes);
            frames(&mut console, 30);
            let before = if console.load_state(other) {
                peak(&frames(&mut console, 3))
            } else {
                0
            };
            assert!(console.load_state(&good));
            let after = frames(&mut console, 90);
            assert!(peak(&after) <= 2 * peak(&plain) + before, "mapper {mapper}");
            let end = plain.len() - 2000;
            // The sample clock is not the same one, so edges fall elsewhere: compare means.
            let mean = |s: &[i16]| s.iter().map(|s| i64::from(*s)).sum::<i64>() / s.len() as i64;
            let drift = mean(&plain[end..]) - mean(&after[end..]);
            assert!(drift.abs() < 100, "mapper {mapper}: {drift}");
        }
    }
}
