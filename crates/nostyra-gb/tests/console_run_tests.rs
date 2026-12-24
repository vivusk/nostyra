//! Whole-machine checks on the project's own test ROMs: they change the colours, react to a
//! button, play a tone and count boots in battery RAM.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::SavedState;
use nostyra_gb_libretro::{cartridge::Cartridge, console::Console};

const ROMS: [&[u8]; 2] = [
    include_bytes!("../../../test-assets/roms/nostyra-test.gb"),
    include_bytes!("../../../test-assets/roms/nostyra-test.gbc"),
];
const START: u8 = 0x80;

fn consoles() -> [Console; 2] {
    ROMS.map(|rom| Console::new(&Cartridge::parse(rom).unwrap()))
}

fn run(console: &mut Console, frames: usize, buttons: u8, render: bool) -> Vec<i16> {
    console.audio().clear();
    for _ in 0..frames {
        console.run_frame(buttons, render);
    }
    std::mem::take(console.audio())
}

fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

#[test]
fn shows_a_picture_and_reacts_to_buttons() {
    for (mut idle, mut held) in consoles().into_iter().zip(consoles()) {
        run(&mut idle, 60, 0, true);
        run(&mut held, 60, START, true);
        assert!(idle.picture() != held.picture());
        let before = idle.picture().to_vec();
        run(&mut idle, 10, 0, true);
        assert!(before != idle.picture());
    }
}

#[test]
fn plays_a_tone_at_the_right_rate() {
    for mut console in consoles() {
        run(&mut console, 60, 0, true);
        let samples = run(&mut console, 60, 0, true);
        // 60 frames of 70224 clocks, 64 to a sample.
        assert!((samples.len() / 2).abs_diff(65_835) <= 2);
        assert!(samples.iter().any(|s| s.unsigned_abs() > 1000), "silent");
        // The square wave is about 440 Hz: two sign changes per period.
        let left: Vec<i16> = samples.iter().step_by(2).copied().collect();
        let crossings = left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        assert!((870..=890).contains(&crossings), "{crossings} crossings");
    }
}

#[test]
fn a_restored_state_replays_exactly() {
    for mut console in consoles() {
        run(&mut console, 100, 0, true);
        let saved = state(&mut console);
        let mut replay = || {
            assert!(console.load_state(&saved));
            let sound = run(&mut console, 50, START, true);
            (sound, console.picture().to_vec(), state(&mut console))
        };
        let first = replay();
        let again = replay();
        assert!(first.1 == again.1 && first.2 == again.2);
        // Samples do not begin at the same clock.
        assert!(first.0.len().abs_diff(again.0.len()) <= 2);
    }
}

#[test]
fn skipping_pictures_and_muting_do_not_change_the_game() {
    for (mut shown, mut hidden) in consoles().into_iter().zip(consoles()) {
        hidden.set_muted(true);
        for part in 0..20 {
            let buttons = if part % 3 == 0 { START } else { 0 };
            run(&mut shown, 10, buttons, true);
            run(&mut hidden, 10, buttons, false);
            assert!(state(&mut shown) == state(&mut hidden), "part {part}");
        }
        // Drawn again, the picture is the same at once.
        hidden.set_muted(false);
        run(&mut shown, 2, 0, true);
        run(&mut hidden, 2, 0, true);
        assert!(shown.picture() == hidden.picture());
    }
}

#[test]
fn battery_ram_counts_boots() {
    for mut console in consoles() {
        run(&mut console, 10, 0, true);
        let first = console.battery_ram()[0];
        console.reset();
        run(&mut console, 10, 0, true);
        assert_eq!(console.battery_ram()[0], first.wrapping_add(1));
    }
}

#[test]
fn damaged_states_are_refused_or_survived() {
    for mut console in consoles() {
        run(&mut console, 30, 0, true);
        let good = state(&mut console);
        assert!(!console.load_state(&good[..good.len() - 1]));
        assert!(!console.load_state(&vec![0; good.len()]));
        // Garbage behind a valid header must never panic or hang. Memory comes first, so
        // keeping that intact lets the program run on with damaged registers.
        let mut seed = 7u32;
        for round in 0..200 {
            let intact = if round % 2 == 0 { 16 } else { 0x2_0000 };
            let start = intact.min(good.len() * 9 / 10);
            let mut bad = good.clone();
            for byte in &mut bad[start..] {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *byte = (seed >> 24) as u8;
            }
            assert!(console.load_state(&bad));
            run(&mut console, 3, 0, true);
        }
    }
}
