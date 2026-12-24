//! Our own cores (`crates/nostyra-*`) with the self-written test ROMs: the full
//! in-process check set, then the runner's own state files beside those of the default
//! core.
//! One session at a time under `CORE_LOCK`. Skipped, with a note, when the core was
//! not built (`cargo build -p nostyra-<family>`); `NOSTYRA_REQUIRE_OWN_CORES=1` makes that a
//! failure.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::sync::PoisonError;

use system_catalog::{
    CoreSpec, NOSTYRA_ATARI, NOSTYRA_GB, NOSTYRA_GBA, NOSTYRA_LYNX, NOSTYRA_NES, NOSTYRA_SEGA,
    NOSTYRA_SNES,
};

use crate::real_core_session_loader::{core_built, how_to_get, load_session};
use crate::run_ahead_core_tests::{check_run_ahead_audio, RunAheadExpectations, EXACT_RUN_AHEAD};
use crate::runner_real_core_suite::{
    check_frames_and_input, repo, run_core_checks, run_state_checks, scratch, CORE_LOCK,
};

#[path = "own_core_state_files_checks_tests.rs"]
mod state_files_checks;
use state_files_checks::{assert_untouched, check_state_files_of_a_launch, write_foreign_states};

/// What each system's core guarantees when all runs share one session.
/// - Audio: the synths are not in the states (SNES and Atari 2600 excepted), so each
///   run starts with the sound the previous one left, with run-ahead or without. That
///   run-ahead itself changes no sample is checked for every system by
///   `check_run_ahead_audio`, one session per run.
/// - GBA: a load moves the start time of the four timers to at most 2^26 clocks ago (4
///   bytes each); nothing reads it for a timer that is off, and a running one is newer.
/// - GB: the test ROM has an MBC3 with a clock, which ends the state: five counters, the same
///   five latched, the Unix time and a fraction. When a second passes between two runs, 3
///   of these 26 bytes differ, 5 after a minute (measured), and no other byte of the state.
///   The GBC ROM has no clock: exact.
fn expectations(system_id: &str) -> RunAheadExpectations {
    RunAheadExpectations {
        exact_audio: matches!(system_id, "snes" | "atari2600"),
        state_jitter_bytes: if system_id == "gba" { 16 } else { 0 },
        clock_at_end: if system_id == "gb" { 26 } else { 0 },
        ..EXACT_RUN_AHEAD
    }
}

/// Whether the test ROM counts its boots in battery RAM (the reset check needs it).
fn counts_boots(system_id: &str) -> bool {
    !matches!(system_id, "sg1000" | "atari2600" | "atari7800" | "lynx")
}

/// Runs `core` on `(system id, test ROM)` pairs.
fn run_suite(core: &'static CoreSpec, roms: &[(&str, &str)]) {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(core.id) {
        eprintln!("skipped: {}", how_to_get(core.id));
        return;
    }
    for &(system, file) in roms {
        eprintln!("{} suite: {system} {file}", core.id);
        let system = system_catalog::system(system).unwrap();
        let rom = repo(&format!("test-assets/roms/{file}"));
        let temp = scratch(&format!("core-suite-{}", core.id));
        let foreign = write_foreign_states(temp.path());
        let mut session = load_session(core.id, &rom, temp.path());
        assert_eq!(
            config_layers::core_layer_id(&session.core_info().name),
            core.id
        );
        check_frames_and_input(&mut session);
        let run_checks = if counts_boots(system.id) {
            run_core_checks
        } else {
            run_state_checks
        };
        run_checks(&mut session, temp.path(), expectations(system.id));
        assert_untouched(&foreign);
        drop(session);
        check_run_ahead_audio(|| load_session(core.id, &rom, temp.path()));
        check_state_files_of_a_launch(core, system, &rom);
    }
}

#[test]
fn runner_real_core_suite_nostyra_snes() {
    run_suite(&NOSTYRA_SNES, &[("snes", "nostyra-test.sfc")]);
}

#[test]
fn runner_real_core_suite_nostyra_nes() {
    run_suite(&NOSTYRA_NES, &[("nes", "nostyra-test.nes")]);
}

#[test]
fn runner_real_core_suite_nostyra_gb() {
    let roms = [("gb", "nostyra-test.gb"), ("gbc", "nostyra-test.gbc")];
    run_suite(&NOSTYRA_GB, &roms);
}

#[test]
fn runner_real_core_suite_nostyra_gba() {
    run_suite(&NOSTYRA_GBA, &[("gba", "nostyra-test.gba")]);
}

#[test]
fn runner_real_core_suite_nostyra_sega() {
    let roms = [
        ("genesis", "nostyra-test.gen"),
        ("sms", "nostyra-test.sms"),
        ("gg", "nostyra-test.gg"),
        ("sg1000", "nostyra-test.sg"),
    ];
    run_suite(&NOSTYRA_SEGA, &roms);
}

#[test]
fn runner_real_core_suite_nostyra_atari() {
    let roms = [
        ("atari2600", "nostyra-test.a26"),
        ("atari7800", "nostyra-test.a78"),
        ("atari7800", "nostyra-test-7800.bin"),
    ];
    run_suite(&NOSTYRA_ATARI, &roms);
}

#[test]
fn runner_real_core_suite_nostyra_lynx() {
    let roms = [("lynx", "nostyra-test.o"), ("lynx", "nostyra-test.lnx")];
    run_suite(&NOSTYRA_LYNX, &roms);
}
