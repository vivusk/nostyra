//! Whole consoles, with the project's own test ROMs.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{Content, Input, Machine, Memory, Outputs, SavedState};
use nostyra_sega_libretro::libretro_core::Console;

const ROMS: [(&str, &[u8]); 4] = [
    (
        "a.gen",
        include_bytes!("../../../test-assets/roms/nostyra-test.gen"),
    ),
    (
        "a.sms",
        include_bytes!("../../../test-assets/roms/nostyra-test.sms"),
    ),
    (
        "a.gg",
        include_bytes!("../../../test-assets/roms/nostyra-test.gg"),
    ),
    (
        "a.sg",
        include_bytes!("../../../test-assets/roms/nostyra-test.sg"),
    ),
];
const ALL: Outputs = Outputs {
    video: true,
    audio: true,
};
const NONE: Outputs = Outputs {
    video: false,
    audio: false,
};

fn load((name, data): (&str, &[u8])) -> Console {
    let content = Content {
        data,
        path: Some(name),
    };
    Console::load(&content, &|_| None).unwrap()
}

fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

fn input(frame: usize) -> Input {
    let mut input = Input::NONE;
    input.pads[0] = (frame / 7) as u16 & 0xFFF;
    input.pads[1] = (frame / 5) as u16 & 0xFFF;
    input
}

#[test]
fn skipping_and_muting_change_nothing_the_game_can_see() {
    for rom in ROMS {
        let mut consoles = [load(rom), load(rom), load(rom)];
        for frame in 0..200 {
            for (which, console) in consoles.iter_mut().enumerate() {
                let outputs = match which {
                    0 => ALL,
                    1 => NONE,
                    _ => Outputs {
                        video: frame % 3 == 0,
                        audio: frame % 5 < 2,
                    },
                };
                console.step(&input(frame), outputs);
                console.audio().clear();
            }
            let [all, none, some] = consoles.each_mut().map(state);
            assert!(all == none && all == some, "{} frame {frame}", rom.0);
        }
    }
}

#[test]
fn a_loaded_state_goes_on_like_the_original() {
    for rom in ROMS {
        let mut first = load(rom);
        for frame in 0..100 {
            first.step(&input(frame), ALL);
        }
        let saved = state(&mut first);
        let mut second = load(rom);
        assert!(second.load_state(&saved), "{}", rom.0);
        assert!(state(&mut second) == saved, "{}", rom.0);
        for frame in 100..150 {
            first.step(&input(frame), ALL);
            second.step(&input(frame), ALL);
            assert!(first.picture().pixels == second.picture().pixels);
        }
        assert!(state(&mut first) == state(&mut second), "{}", rom.0);
    }
}

#[test]
fn states_of_other_systems_are_refused() {
    for (at, rom) in ROMS.into_iter().enumerate() {
        let saved = state(&mut load(rom));
        for (other, rom) in ROMS.into_iter().enumerate() {
            assert_eq!(load(rom).load_state(&saved), at == other);
        }
    }
}

#[test]
fn damaged_states_do_no_harm() {
    for rom in ROMS {
        let mut console = load(rom);
        console.step(&Input::NONE, ALL);
        let good = state(&mut console);
        let mut seed = 1_u32;
        for _ in 0..200 {
            let mut bad = good.clone();
            for _ in 0..200 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = 16 + seed as usize / 7 % (bad.len() - 16);
                bad[at] = (seed >> 24) as u8;
            }
            assert!(console.load_state(&bad));
            console.step(&Input::NONE, ALL);
            console.audio().clear();
        }
    }
}

#[test]
fn the_test_roms_count_draw_and_sound() {
    for rom in ROMS {
        let mut console = load(rom);
        assert_eq!(console.memory(Memory::Battery).is_empty(), rom.0 == "a.sg");
        for _ in 0..60 {
            console.step(&Input::NONE, ALL);
        }
        let counter = console.memory(Memory::Work)[0];
        assert!((55..=60).contains(&counter), "{} {counter}", rom.0);
        let color = console.picture().pixels[0];
        console.step(&Input::NONE, ALL);
        assert_ne!(console.picture().pixels[0], color);
        assert!(console.audio().iter().any(|s| s.unsigned_abs() > 1000));
        if rom.0 != "a.sg" {
            assert_eq!(console.memory(Memory::Battery), [1, 0xA5]);
            console.reset();
            console.step(&Input::NONE, ALL);
            assert_eq!(console.memory(Memory::Battery), [2, 0xA5]);
        }
    }
}
