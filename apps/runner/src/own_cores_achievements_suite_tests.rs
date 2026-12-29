//! RetroAchievements on our own cores (`crates/nostyra-*`): the fake sets of
//! `achievements_real_core_suite_tests` on every system they play, and what each of them
//! shows at the RA addresses, held against the system's standard core on the same test ROM.
//! Skipped, with a note, when a core was not built. For a run that has to count:
//! `cargo build -p nostyra-snes -p nostyra-nes -p nostyra-gb -p nostyra-gba -p nostyra-sega
//! -p nostyra-atari -p nostyra-lynx -p nostyra-psx -p nostyra-nds -p nostyra-n64
//! -p nostyra-dreamcast -p nostyra-psp -p nostyra-ps2`, then
//! `NOSTYRA_REQUIRE_OWN_CORES=1 cargo test -p nostyra-runner own_cores_achievements_suite -- --nocapture`: a missing core of ours fails.
//! A standard core that is not installed only skips the comparison with it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::ops::Range;
use std::sync::PoisonError;

use system_catalog::{cores_for_system, PSP};

use crate::achievements_real_core_loader::load_ra_core;
use crate::achievements_real_core_suite_tests::run_case_on;
use crate::psp_real_core_suite_tests::checks::boot;
use crate::ra_memory_regions_real_core_tests::{check_system, Probe, CASES};
use crate::runner_real_core_suite::{repo, CORE_LOCK};

/// Our core of `system`, if it has one.
fn own_core(system: &str) -> Option<&'static str> {
    let cores = cores_for_system(system);
    cores.iter().find(|core| core.experimental).map(|c| c.id)
}

/// `frames`: when the achievement unlocks in softcore and, after a reset, in hardcore. As on
/// the standard core, unless noted.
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
    own_cores_achievements_suite_psx => "psx", (21, 21);
    own_cores_achievements_suite_nds => "nds", (21, 21); // A frame later than on melonDS DS.
    own_cores_achievements_suite_n64 => "n64", (21, 21);
    own_cores_achievements_suite_dreamcast => "dreamcast", (20, 20);
    own_cores_achievements_suite_psp => "psp", (21, 21);
    own_cores_achievements_suite_ps2 => "ps2", (20, 20);
}

#[test]
fn own_cores_achievements_suite_has_every_system() {
    let own: Vec<_> = system_catalog::ALL_SYSTEMS
        .iter()
        // RetroAchievements has none for the GameCube and the Wii.
        .filter(|system| system.ra_console_id.is_some() && own_core(system.id).is_some())
        .map(|system| system.id)
        .collect();
    assert_eq!(own.len(), 18);
    for system in own {
        assert!(TESTED.contains(&system), "{system}");
        assert!(CASES.iter().any(|(id, ..)| *id == system), "{system}");
    }
}

/// RA addresses of a system, one row for each range.
pub(crate) type Table = &'static [(&'static str, Range<usize>)];

/// Where only the standard core shows something.
const ONLY_IN_THE_DEFAULT_CORE: Table = &[
    // mGBA shows 64 KiB for a cartridge with 32 KiB of SRAM.
    ("gba", 0x5_0000..0x5_8000),
    // melonDS DS shows the main memory's mirrors in the place for the memory of a DSi.
    ("nds", 0x40_0000..0x100_0000),
];

/// Other contents after the same frames.
///
/// Of the Game Boy's registers our core shows what the program would read. mGBA shows what it
/// has stored: bits that always read as 1 are 0 there, and so are registers that do not exist.
pub(crate) const OTHER_CONTENTS: Table = &[
    // What is left of the start-up program's pictures: the trademark sign and, on the Color,
    // the end of the logo. Ours leaves out the first and clears the second away.
    ("gb", 0x8190..0x81A0),
    ("gb", 0x9910..0x9911),
    ("gbc", 0x8010..0x8030),
    ("gbc", 0x8190..0x81A0),
    // SC and a gap; on the Color also DIV, because its start-up program ends at another time.
    ("gb", 0xFF02..0xFF04),
    ("gbc", 0xFF02..0xFF05),
    // TAC and a gap.
    ("gb", 0xFF07..0xFF0F),
    ("gbc", 0xFF07..0xFF0F),
    // The write-only parts of the sound registers, gaps, and the unused bits of NR52. The two
    // bits of NR11 that can be read are the same.
    ("gb", 0xFF11..0xFF12),
    ("gb", 0xFF13..0xFF16),
    ("gb", 0xFF18..0xFF1A),
    ("gb", 0xFF1D..0xFF20),
    ("gb", 0xFF23..0xFF24),
    ("gb", 0xFF26..0xFF30),
    ("gbc", 0xFF11..0xFF12),
    ("gbc", 0xFF13..0xFF16),
    ("gbc", 0xFF18..0xFF1A),
    ("gbc", 0xFF1D..0xFF20),
    ("gbc", 0xFF23..0xFF24),
    ("gbc", 0xFF26..0xFF30),
    // The Color starts with a pattern in the wave table, mGBA with zeros.
    ("gbc", 0xFF31..0xFF40),
    // The highest bit of STAT.
    ("gb", 0xFF41..0xFF42),
    ("gbc", 0xFF41..0xFF42),
    // The last sprite copy, before there was one.
    ("gbc", 0xFF46..0xFF47),
    // The switch that turned the start-up program off, write-only; gaps, KEY1 and VBK.
    ("gb", 0xFF50..0xFF51),
    ("gbc", 0xFF4C..0xFF51),
    // RP, gaps and BCPS, then OCPS, OPRI, a gap, SVBK, a gap, and 0xFF75.
    ("gbc", 0xFF56..0xFF69),
    ("gbc", 0xFF6A..0xFF6B),
    ("gbc", 0xFF6C..0xFF72),
    ("gbc", 0xFF75..0xFF76),
    // Gaps.
    ("gb", 0xFF78..0xFF80),
    ("gbc", 0xFF78..0xFF80),
    // Memory that the ROM never writes. Work RAM (and its mirror) begins with a pattern in
    // mGBA and with zeros here, and mGBA's start leaves other things in high RAM.
    ("gbc", 0xC000..0xFE00),
    ("gbc", 0x1_0000..0x1_6000),
    ("gbc", 0xFF84..0xFFFF),
    // The counters, because the ROM starts a frame sooner here, and what Handy's start
    // leaves on the stack.
    ("lynx", 0x81..0x83),
    ("lynx", 0x1F6..0x200),
    // The 64 KiB that belong to the BIOS: both cores have one of their own.
    ("psx", 0..0x1_0000),
    // The frame counter: PCSX ReARMed starts the disc a frame sooner.
    ("psx", 0xF_0000..0xF_0001),
    // The size of the memory, which the console's start leaves for the game. Mupen64Plus-Next
    // leaves nothing.
    ("n64", 0x31A..0x31B),
    ("n64", 0x3F2..0x3F3),
    // The last byte of what comes back from the controllers: the order to ask them, which
    // Mupen64Plus-Next takes back.
    ("n64", 0xE_003C..0xE_003D),
    // The frame counter: melonDS DS starts the program a frame sooner.
    ("nds", 0x3F_0008..0x3F_0009),
    // What the console's start leaves: numbers of the card and the settings of the user.
    ("nds", 0x3F_F800..0x3F_FD00),
    // What belongs to the system: each core has its own. It also writes the numbers of its
    // functions into the program's list of them.
    ("psp", 0..0x80_0000),
    ("psp", 0x80_5058..0x80_50AC),
    // The buttons, with the time when they were read and with bytes of no meaning.
    ("psp", 0x80_5130..0x80_5140),
    // The frame counter: PPSSPP starts the program when it is ready.
    ("psp", 0x80_5F50..0x80_5F54),
    // The number of the thread at both ends of its stack, and behind it what PPSSPP leaves.
    ("psp", 0x1FC_0000..0x1FC_0004),
    ("psp", 0x1FF_FFC0..0x200_0000),
    // The first MiB belongs to the BIOS, which our core does without.
    ("ps2", 0..0x10_0000),
    // The frame counter and the colour made from it: a BIOS takes longer to start the program.
    ("ps2", 0x10_0480..0x10_0481),
    ("ps2", 0x10_8004..0x10_8005),
];

pub(crate) fn listed(table: Table, system: &str, address: usize) -> bool {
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
        if system == PSP.id {
            continue; // `own_cores_achievements_suite_psp_memory_is_where_ppsspp_has_it`
        }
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

/// The same for the PSP. PPSSPP starts the program on a thread of its own, which has to be
/// waited for.
#[test]
fn own_cores_achievements_suite_psp_memory_is_where_ppsspp_has_it() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let rom = "nostyra-test-psp.iso";
    let counter = [Probe::Changes(0x80_5F50)];
    let ours = match check_system(PSP.id, own_core(PSP.id), rom, &counter, None) {
        Ok(ours) => ours,
        Err(reason) => return println!("not compared ({reason})"),
    };
    let rom = repo(&format!("test-assets/roms/{rom}"));
    let mut ppsspp = match load_ra_core(PSP.id, None, &rom, None) {
        Ok(core) => core.session,
        Err(reason) => return println!("not compared ({reason})"),
    };
    boot(&mut ppsspp, 60);
    let theirs = ppsspp.system_ram().unwrap();
    // The first model's memory. The table has room for the later ones, which had twice as much.
    assert_eq!(theirs.len(), 32 << 20);
    for (address, ours) in ours.iter().enumerate() {
        let theirs = theirs.get(address);
        if !listed(OTHER_CONTENTS, PSP.id, address) {
            assert_eq!(ours.as_ref(), theirs, "${address:X}");
        }
    }
}
