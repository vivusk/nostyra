//! States with our own test programs: the small one, and the one that keeps all units busy.

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use crate::console::Console;

pub const SMALL: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.z64");
pub const LOAD: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test-n64-load.z64");

pub fn run(console: &mut Console, frames: u32, video: bool, audio: bool) {
    for _ in 0..frames {
        console.run_frame(&Input::NONE, Outputs { video, audio });
        console.audio().clear();
    }
}

pub fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    console.save_state(&mut state);
    state
}

#[test]
fn a_state_goes_on_where_it_was_made() {
    for rom in [SMALL, LOAD] {
        let mut console = Console::new(rom).unwrap();
        run(&mut console, 25, true, true);
        let early = state(&mut console);
        run(&mut console, 20, true, true);
        let late = state(&mut console);
        assert!(early != late, "the program does nothing");
        // In a machine that knows nothing of it, and in the one that is further already.
        for mut other in [Console::new(rom).unwrap(), console] {
            assert!(other.load_state(&early));
            assert!(state(&mut other) == early);
            run(&mut other, 20, true, true);
            assert!(state(&mut other) == late);
        }
    }
}

#[test]
fn what_is_not_shown_or_heard_happens_all_the_same() {
    let run_with = |video, audio| {
        let mut console = Console::new(LOAD).unwrap();
        run(&mut console, 45, video, audio);
        state(&mut console)
    };
    let all = run_with(true, true);
    assert!(run_with(false, true) == all, "without pictures");
    assert!(run_with(true, false) == all, "without sound");
    assert!(run_with(false, false) == all, "without both");
}

/// The programs count their pictures at this place.
#[test]
fn the_load_program_reaches_its_thirty_pictures_per_second() {
    let mut console = Console::new(LOAD).unwrap();
    run(&mut console, 60, false, false);
    let before = console.ram.read32(0xF_0000);
    run(&mut console, 60, false, false);
    assert_eq!(console.ram.read32(0xF_0000) - before, 30);
}
