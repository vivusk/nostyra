//! RetroAchievements on our own cores (`crates/nostyra-*`): the fake sets of
//! `achievements_real_core_suite_tests` on every system they play, and what each of them
//! shows at the RA addresses, held against the system's default core on the same test ROM.
//! Skipped, with a note, when a core was not built. For a run that has to count:
//! `cargo build -p nostyra-snes -p nostyra-nes -p nostyra-gb -p nostyra-gba -p nostyra-sega
//! -p nostyra-atari -p nostyra-lynx`, then `NOSTYRA_REQUIRE_OWN_CORES=1 cargo test -p
//! nostyra-runner own_cores_achievements_suite -- --nocapture`: a missing core of ours fails.
//! A default core that is not installed only skips the comparison with it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::ops::Range;
use std::sync::PoisonError;

use system_catalog::cores_for_system;

use crate::achievements_real_core_suite_tests::run_case_on;
use crate::ra_memory_regions_real_core_tests::{check_system, CASES};
use crate::runner_real_core_suite::CORE_LOCK;

/// Our core of `system`, if it has one.
fn own_core(system: &str) -> Option<&'static str> {
    let cores = cores_for_system(system);
    cores.iter().find(|core| core.experimental).map(|c| c.id)
}

/// `frames`: when the achievement unlocks in softcore and, after a reset, in hardcore. As on
/// the default core, unless noted.
fn run_case(system: &str, frames: (u32, u32)) {
    let core = own_core(system).expect("a core of ours");
    run_case_on(Some(core), system, (Some(frames.0), Some(frames.1)));
}

macro_rules! own_core_suites {
    ($($test:ident => $system:literal, $frames:expr;)*) => {
        $(
            #[test]
            fn $test() {
                run_case($system, $frames);
            }
        )*

        /// The systems tested here.
        const TESTED: &[&str] = &[$($system),*];
    };
}

own_core_suites! {
    own_cores_achievements_suite_snes => "snes", (21, 21);
    own_cores_achievements_suite_nes => "nes", (7, 6); // After a reset the ROM is ready two frames sooner than on Mesen.
    own_cores_achievements_suite_gb => "gb", (21, 21);
    own_cores_achievements_suite_gbc => "gbc", (21, 21);
    own_cores_achievements_suite_gba => "gba", (21, 21);
    own_cores_achievements_suite_genesis => "genesis", (21, 21);
    own_cores_achievements_suite_sms => "sms", (21, 21);
    own_cores_achievements_suite_gg => "gg", (21, 21);
    own_cores_achievements_suite_sg1000 => "sg1000", (21, 21);
    own_cores_achievements_suite_atari2600 => "atari2600", (21, 21);
    own_cores_achievements_suite_atari7800 => "atari7800", (20, 20);
    own_cores_achievements_suite_lynx => "lynx", (16, 16); // A frame sooner than on Handy.
}

#[test]
fn own_cores_achievements_suite_has_every_system() {
    let own: Vec<_> = system_catalog::ALL_SYSTEMS
        .iter()
        .filter(|system| own_core(system.id).is_some())
        .map(|system| system.id)
        .collect();
    assert_eq!(own.len(), 12);
    for system in own {
        assert!(TESTED.contains(&system), "{system}");
        assert!(CASES.iter().any(|(id, ..)| *id == system), "{system}");
    }
}

/// RA addresses of a system, one row for each range.
type Table = &'static [(&'static str, Range<usize>)];

/// Where only the default core shows something.
const ONLY_IN_THE_DEFAULT_CORE: Table = &[
    // ROM, video and sprite memory and the registers: our map has RAM only.
    ("gb", 0..0xA000),
    ("gb", 0xFE00..0xFF80),
    ("gb", 0xFFFF..0x1_0000),
    ("gbc", 0..0xA000),
    ("gbc", 0xFE00..0xFF80),
    ("gbc", 0xFFFF..0x1_0000),
    // mGBA shows 64 KiB for a cartridge with 32 KiB of SRAM.
    ("gba", 0x5_0000..0x5_8000),
];

/// Other contents after the same frames.
const OTHER_CONTENTS: Table = &[
    // Memory that the ROM never writes. Work RAM (and its mirror) begins with a pattern in
    // mGBA and with zeros here, and mGBA's start leaves other things in high RAM.
    ("gbc", 0xC000..0xFE00),
    ("gbc", 0x1_0000..0x1_6000),
    ("gbc", 0xFF84..0xFFFF),
    // The counters, because the ROM starts a frame sooner here, and what Handy's start
    // leaves on the stack.
    ("lynx", 0x81..0x83),
    ("lynx", 0x1F6..0x200),
];

fn listed(table: Table, system: &str, address: usize) -> bool {
    table
        .iter()
        .any(|(id, range)| *id == system && range.contains(&address))
}

/// Byte for byte over the whole address space, after 60 frames of the test ROM.
#[test]
fn own_cores_achievements_suite_memory_is_where_the_default_core_has_it() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    for &(system, rom, probes) in CASES {
        let Some(core) = own_core(system) else {
            continue;
        };
        let ours = check_system(system, Some(core), rom, probes, None);
        let theirs = check_system(system, None, rom, probes, None);
        let (ours, theirs) = match (ours, theirs) {
            (Ok(ours), Ok(theirs)) => (ours, theirs),
            (Err(reason), _) | (_, Err(reason)) => {
                println!("{system}: not compared ({reason})");
                continue;
            }
        };
        assert_eq!(ours.len(), theirs.len(), "{system}");
        for (address, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
            if listed(ONLY_IN_THE_DEFAULT_CORE, system, address) {
                assert_eq!(*ours, None, "{system} ${address:X}: now mapped");
            } else if !listed(OTHER_CONTENTS, system, address) {
                assert_eq!(ours, theirs, "{system} ${address:X}");
            }
        }
    }
}
