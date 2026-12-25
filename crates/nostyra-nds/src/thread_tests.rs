//! The drawing thread must not make any difference, whatever the machine does meanwhile.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use crate::console::Console;
use crate::raster_helper::Helper;
use crate::state_tests::{state, Random, EFFECTS_ROM, LOAD_ROM};

/// Without and with a thread.
fn pair(rom: &[u8]) -> [Console; 2] {
    let mut consoles = [rom, rom].map(|rom| Console::start(rom).unwrap());
    // Not `draw_on_a_thread`, which wants a second processor.
    consoles[1].raster.use_helper(Helper::start());
    assert!(consoles[1].raster.draws_on_a_thread());
    consoles
}

fn step(consoles: &mut [Console; 2], video: bool, when: &str) {
    for console in &mut *consoles {
        console.step(&Input::NONE, Outputs { video, audio: true });
    }
    let [one, two] = consoles;
    if video {
        let mut pixels = one.picture.iter().zip(&two.picture);
        let place = pixels.position(|(a, b)| a != b);
        assert!(place.is_none(), "{when}: the pictures differ at {place:?}");
    }
    assert!(one.audio == two.audio, "{when}: the sound differs");
}

#[test]
fn programs_run_the_same_with_and_without_a_thread() {
    // The effects program shows something else every 256 frames.
    for (rom, frames) in [(LOAD_ROM, 120), (EFFECTS_ROM, 1100)] {
        let mut consoles = pair(rom);
        for frame in 0..frames {
            step(&mut consoles, frame % 5 != 4, &format!("frame {frame}"));
            if frame % 40 == 39 {
                let [one, two] = &mut consoles;
                assert!(state(one) == state(two), "state in frame {frame}");
            }
        }
    }
}

/// States, resets, pictures that nobody looks at, and a thread that comes and goes.
#[test]
fn the_thread_can_be_disturbed_at_any_time() {
    let mut random = Random(9);
    let mut consoles = pair(EFFECTS_ROM);
    let mut saved = consoles.each_mut().map(state);
    for round in 0..500 {
        let when = format!("round {round}");
        step(&mut consoles, !random.next().is_multiple_of(4), &when);
        match random.next() % 24 {
            0 => saved = consoles.each_mut().map(state),
            1 | 2 => {
                for (console, state) in consoles.iter_mut().zip(&saved) {
                    assert!(console.load_state(state));
                }
            }
            3 => consoles[1].raster.use_helper(Helper::start()),
            4 => {
                // Jumps to another picture.
                let frames = random.next() % 60;
                for console in &mut consoles {
                    for _ in 0..frames {
                        console.step(
                            &Input::NONE,
                            Outputs {
                                video: false,
                                audio: false,
                            },
                        );
                    }
                }
            }
            _ => {}
        }
        assert!(saved[0] == saved[1], "{when}");
    }
}

#[test]
fn a_reset_keeps_the_choice() {
    let [mut one, _] = pair(LOAD_ROM);
    one.reset();
    assert!(!one.raster.draws_on_a_thread());
    if std::thread::available_parallelism().is_ok_and(|count| count.get() > 1) {
        one.raster.draw_on_a_thread(true);
        one.reset();
        assert!(one.raster.draws_on_a_thread());
    }
}

/// The frontend reports every change of any option.
#[test]
fn a_thread_that_cannot_be_is_asked_for_once() {
    let [mut one, _] = pair(LOAD_ROM);
    one.options_changed(&|_| None);
    // As if it could not be started.
    one.raster.use_helper(None);
    one.options_changed(&|_| None);
    assert!(!one.raster.draws_on_a_thread());
}
