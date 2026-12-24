//! Whole-machine checks on the project's own test ROM: it ramps the backdrop colour, tints
//! it while a button is held, plays a tone and counts boots in battery RAM.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::SavedState;
use nostyra_snes_libretro::{cartridge::Cartridge, console::Console};

const ROM: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.sfc");
const START: u16 = 0x1000;

fn console() -> Console {
    Console::new(&Cartridge::parse(ROM, |_| None).unwrap())
}

fn run(console: &mut Console, frames: usize, pad: u16, render: bool) -> Vec<i16> {
    console.audio().clear();
    for _ in 0..frames {
        console.run_frame([pad, 0], render);
    }
    std::mem::take(console.audio())
}

fn picture(console: &mut Console) -> Vec<u32> {
    console.picture().0.to_vec()
}

fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

#[test]
fn shows_a_picture_and_reacts_to_buttons() {
    let (mut idle, mut held) = (console(), console());
    run(&mut idle, 60, 0, true);
    run(&mut held, 60, START, true);
    assert_ne!(picture(&mut idle), picture(&mut held));
    let before = picture(&mut idle);
    run(&mut idle, 10, 0, true);
    assert_ne!(before, picture(&mut idle));
}

#[test]
fn plays_a_tone_at_the_right_rate() {
    let mut console = console();
    run(&mut console, 60, 0, true);
    let samples = run(&mut console, 60, 0, true);
    // 60 frames of 262 × 1364 clocks at 32040 Hz.
    assert!(
        (samples.len() / 2).abs_diff(31_987) <= 2,
        "{}",
        samples.len() / 2
    );
    assert!(samples.iter().any(|s| s.unsigned_abs() > 1000), "silent");
    // The square wave is about 440 Hz: two sign changes per period.
    let left: Vec<i16> = samples.iter().step_by(2).copied().collect();
    let crossings = left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
    assert!(
        (800..=960).contains(&crossings),
        "{crossings} zero crossings"
    );
}

#[test]
fn a_restored_state_replays_exactly() {
    let mut console = console();
    run(&mut console, 100, 0, true);
    let saved = state(&mut console);
    let first = (
        run(&mut console, 50, START, true),
        picture(&mut console),
        state(&mut console),
    );
    assert!(console.load_state(&saved));
    let again = (
        run(&mut console, 50, START, true),
        picture(&mut console),
        state(&mut console),
    );
    assert!(first == again, "the replay differs");
}

#[test]
fn skipping_pictures_does_not_change_the_game() {
    let (mut drawn, mut skipped) = (console(), console());
    let a = run(&mut drawn, 200, 0, true);
    let b = run(&mut skipped, 200, 0, false);
    assert!(a == b, "sound differs");
    assert!(state(&mut drawn) == state(&mut skipped), "state differs");
}

#[test]
fn battery_ram_counts_boots() {
    let mut console = console();
    run(&mut console, 10, 0, true);
    let first = console.battery_ram()[0];
    console.reset();
    run(&mut console, 10, 0, true);
    assert_eq!(console.battery_ram()[0], first.wrapping_add(1));
}

/// Snes9x writes the same 2048 bytes for this ROM: a save file can go back and forth.
#[test]
fn save_files_are_those_of_snes9x() {
    let mut fresh = console();
    run(&mut fresh, 10, 0, true);
    let mut file = [0x60; 2048];
    file[0] = 0x61;
    assert!(fresh.battery_ram() == file);
    file = [0; 2048];
    file[0] = 0x40;
    let mut again = console();
    again.battery_ram().copy_from_slice(&file);
    run(&mut again, 10, 0, true);
    file[0] = 0x41;
    assert!(again.battery_ram() == file);
}

#[test]
fn damaged_states_are_refused_or_survived() {
    let mut console = console();
    run(&mut console, 30, 0, true);
    let good = state(&mut console);
    assert!(!console.load_state(&good[..good.len() - 1]));
    assert!(!console.load_state(&vec![0; good.len()]));
    // Garbage behind a valid tag must never panic or hang.
    let mut seed = 7u32;
    for _ in 0..40 {
        let mut bad = good.clone();
        for byte in &mut bad[16..] {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *byte = (seed >> 24) as u8;
        }
        assert!(console.load_state(&bad));
        run(&mut console, 3, 0, true);
    }
}
