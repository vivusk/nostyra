//! Random programs, run in ways that may not make a difference: with and without skipping
//! of waiting loops, drawn and heard or not, with states loaded in between; and random
//! damage to states, which may give nonsense but no panic and no endless frame.
//!
//! `SEEDS=5000 FIRST=1 FRAMES=20 cargo test --release -p nostyra-sega random_tests` runs
//! more. A failure names the seed; `FIRST` and `SEEDS=1` repeat it.

mod programs;

use std::sync::atomic::{AtomicU64, Ordering};

use nostyra_core_kit::{Content, Input, Machine, Outputs, SavedState};

use crate::libretro_core::Console;
use crate::system::System;
use programs::{eight_bit, mega_drive, Cartridge, Random};

const ALL: Outputs = Outputs {
    video: true,
    audio: true,
};

fn insert(cartridge: &Cartridge) -> Console {
    let path = match cartridge.system {
        System::Sg1000 => "a.sg",
        System::Sms => "a.sms",
        System::GameGear => "a.gg",
        System::MegaDrive => "a.md",
    };
    let content = Content {
        data: &cartridge.rom,
        path: Some(path),
    };
    Console::load(&content, &|_| None).unwrap()
}

fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

fn assert_same(one: &[u8], other: &[u8], what: &str) {
    if let Some(at) = (0..one.len()).find(|&at| one[at] != other[at]) {
        let bytes = [one[at], other[at]];
        panic!("{what}: {bytes:02X?} at {at:#X} of {:#X}", one.len());
    }
}

/// Runs a cartridge in several ways next to each other.
fn compare(cartridge: &Cartridge, r: &mut Random, frames: u64) {
    let new = || insert(cartridge);
    let (mut plain, mut slow, mut mixed, mut ahead) = (new(), new(), new(), new());
    // Its sound means nothing, and neither does its picture.
    let mut scratch = new();
    let mut without_sound = |state_of: &[u8]| {
        assert!(scratch.load_state(state_of));
        scratch.forget_sound();
        state(&mut scratch)
    };
    let mut fresh = false;
    for frame in 0..frames {
        let mut input = Input::NONE;
        input.pads[0] = if r.chance(20) { r.word() } else { 0 };
        input.pads[1] = r.word();
        plain.step(&input, ALL);
        let saved = state(&mut plain);

        crate::NO_SKIPPING.set(true);
        slow.step(&input, ALL);
        crate::NO_SKIPPING.set(false);
        assert_same(
            &saved,
            &state(&mut slow),
            &format!("no skipping, frame {frame}"),
        );
        assert!(
            plain.picture().pixels == slow.picture().pixels,
            "no skipping, picture {frame}"
        );
        assert!(plain.audio() == slow.audio(), "no skipping, sound {frame}");

        // As run-ahead does it: a silent frame that never happened.
        ahead.step(&input, ALL);
        let ahead_state = state(&mut ahead);
        assert_same(&saved, &ahead_state, &format!("run-ahead, frame {frame}"));
        let video = r.chance(50);
        ahead.step(
            &input,
            Outputs {
                video,
                audio: false,
            },
        );
        assert!(ahead.load_state(&ahead_state));
        assert!(plain.audio() == ahead.audio(), "run-ahead, sound {frame}");

        let (video, audio) = (r.chance(60), r.chance(50));
        let what = format!("drawn {video}, heard {audio}, frame {frame}");
        mixed.step(&input, Outputs { video, audio });
        let mixed_state = state(&mut mixed);
        assert_same(&without_sound(&saved), &without_sound(&mixed_state), &what);
        // The end of a long copy may have been in this picture already when the state was
        // made, and the lines before it are not in the state.
        if video && !fresh {
            let (one, two) = (plain.picture(), mixed.picture());
            assert_eq!((one.width, one.height), (two.width, two.height));
            for line in 0..one.height {
                let row = line * one.stride..line * one.stride + one.width;
                assert!(
                    one.pixels[row.clone()] == two.pixels[row],
                    "{what}, line {line}"
                );
            }
        }
        fresh &= !video;
        if r.chance(30) {
            mixed = new();
            assert!(mixed.load_state(&saved));
            assert_same(&saved, &state(&mut mixed), &format!("loaded after {frame}"));
            fresh = true;
        }
        for console in [&mut plain, &mut slow, &mut mixed, &mut ahead] {
            console.audio().clear();
        }
    }
}

/// Changes a few bytes of a state, mostly outside the big memories.
fn damage(state: &mut [u8], cartridge: &Cartridge, battery_ram: usize, r: &mut Random) {
    let end = state.len();
    let windows = if cartridge.system == System::MegaDrive {
        // After the work RAM and the battery memory come the processor and 64 KiB of video
        // memory, then the video chip, the Z80 and its 8 KiB, and all the rest.
        let processor = 0x1_0010 + battery_ram;
        let video = processor + 0x1_0000;
        let sound = video + 0x2000;
        [
            (0x1_0010, 10),
            (processor, 160),
            (video + 80, 450),
            (sound + 200, 3000),
            (end - 60, 60),
        ]
    } else {
        [(end - 1000, 1000); 5]
    };
    for _ in 0..1 + r.below(12) {
        let (start, length) = r.pick(&windows);
        let at = if r.chance(5) {
            16 + r.below(end - 16)
        } else {
            (start + r.below(length)).min(end - 1)
        };
        state[at] = match r.below(4) {
            0 => r.byte() & 3,
            1 => r.pick(&[0x7F, 0x80, 0xFF]),
            _ => r.byte(),
        };
    }
}

fn break_states(cartridge: &Cartridge, r: &mut Random, frames: u64) {
    let mut console = insert(cartridge);
    for _ in 0..4 {
        console.step(&Input::NONE, ALL);
    }
    let good = state(&mut console);
    for _ in 0..frames {
        let mut bad = good.clone();
        damage(&mut bad, cartridge, console.battery_ram_size(), r);
        assert!(console.load_state(&bad));
        for _ in 0..3 {
            console.step(&Input::NONE, ALL);
            console.audio().clear();
        }
    }
}

/// Runs a test for many seeds on four threads; `share` tells how many it gets in percent.
fn for_seeds(share: u64, test: impl Fn(&mut Random, u64) + Sync) {
    let number = |name, default| match std::env::var(name) {
        Ok(text) => text.parse().unwrap(),
        Err(_) => default,
    };
    let (first, frames) = (number("FIRST", 1), number("FRAMES", 8));
    let next = AtomicU64::new(first);
    let end = first + number("SEEDS", share);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= end {
                    break;
                }
                let run = || {
                    test(
                        &mut Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
                        frames,
                    )
                };
                if let Err(error) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
                    crate::NO_SKIPPING.set(false);
                    println!("seed {seed}");
                    std::panic::resume_unwind(error);
                }
            });
        }
    });
}

#[test]
fn eight_bit_programs_run_the_same_in_every_way() {
    for_seeds(60, |r, frames| compare(&eight_bit(r), r, frames));
}

#[test]
fn mega_drive_programs_run_the_same_in_every_way() {
    for_seeds(60, |r, frames| compare(&mega_drive(r), r, frames));
}

#[test]
fn damaged_eight_bit_states_do_no_harm() {
    for_seeds(40, |r, frames| break_states(&eight_bit(r), r, frames));
}

#[test]
fn damaged_mega_drive_states_do_no_harm() {
    for_seeds(40, |r, frames| break_states(&mega_drive(r), r, frames));
}
