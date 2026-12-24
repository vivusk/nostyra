//! States have to go on exactly as the console did, and damaged ones must do no harm.

use nostyra_core_kit::SavedState;

use crate::test_programs::{for_each_seed, noisy_console, state, stir, Random};

#[test]
fn a_loaded_state_goes_on_as_the_console_did() {
    for_each_seed(|seed| {
        let mut console = noisy_console(seed);
        for frame in 0..seed % 5 {
            console.run_frame();
            stir(&mut console, &mut Random(frame));
        }
        let saved = state(&mut console);
        let mut other = noisy_console(seed + 1);
        // Whatever it did before.
        other.run_frame();
        assert!(other.load_state(&saved), "seed {seed}");
        assert!(state(&mut other) == saved, "seed {seed}: not the same");
        for frame in 0..6 {
            for console in [&mut console, &mut other] {
                stir(console, &mut Random(frame));
                console.run_frame();
            }
            assert!(
                state(&mut console) == state(&mut other),
                "seed {seed}, frame {frame}"
            );
        }
    });
}

#[test]
fn damaged_states_do_no_harm() {
    for_each_seed(|seed| {
        let mut random = Random(seed * 99 + 1);
        let mut console = noisy_console(seed);
        for _ in 0..random.below(3) {
            console.run_frame();
        }
        let saved = state(&mut console);
        let small = saved.len() - 0x20_0000;
        for _ in 0..6 {
            let mut damaged = saved.clone();
            for _ in 0..1 + random.below(12) {
                let place = saved.len() - 1 - random.below(small as u32) as usize;
                damaged[place] = [0, 0xFF, 0x80, random.next() as u8][random.below(4) as usize];
            }
            if console.load_state(&damaged) {
                for frame in 0..3 {
                    console.run_frame();
                    stir(&mut console, &mut Random(frame));
                }
                // What came of it is a state like any other.
                let after = state(&mut console);
                assert!(console.load_state(&after));
                assert!(state(&mut console) == after, "seed {seed}: changed");
            }
        }
        assert!(!console.load_state(&saved[..saved.len() - 1]));
        assert!(console.load_state(&saved));
        assert!(state(&mut console) == saved, "seed {seed}");
    });
}
