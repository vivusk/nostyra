//! Our own cores (`crates/nostyra-*`) with the self-written test ROMs: the full
//! in-process check set, then the runner's own state files beside those of the default
//! core.
//! One session at a time under `CORE_LOCK`. Skipped, with a note, when the core was
//! not built (`cargo build -p nostyra-<family>`); `NOSTYRA_REQUIRE_OWN_CORES=1` makes that a
//! failure.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::path::Path;
use std::sync::PoisonError;

use disc_image::test_images::{to_chd, write};
use disc_image::test_pbp_image::{eboot, packed_disc};
use disc_image::test_psp_containers::dvd_chd;
use libretro_host::CoreSession;
use system_catalog::{
    CoreSpec, SaveStateQuality, NOSTYRA_ATARI, NOSTYRA_DREAMCAST, NOSTYRA_GAMECUBE, NOSTYRA_GB,
    NOSTYRA_GBA, NOSTYRA_LYNX, NOSTYRA_N64, NOSTYRA_NDS, NOSTYRA_NES, NOSTYRA_PS2, NOSTYRA_PSP,
    NOSTYRA_PSX, NOSTYRA_SEGA, NOSTYRA_SNES,
};

use crate::dreamcast_real_core_checks_tests::{check_audio_flows, check_frames_and_input_pixels};
use crate::nostyra_gamecube_session_tests::check_program;
use crate::psp_real_core_suite_tests::check_reset_reboots;
use crate::psp_real_core_suite_tests::checks as psp_checks;
use crate::real_core_session_loader::{core_built, how_to_get, load_session};
use crate::run_ahead_core_tests::{check_run_ahead_audio, RunAheadExpectations, EXACT_RUN_AHEAD};
use crate::runner_held_input::HeldInput;
use crate::runner_real_core_suite::{
    check_frames_and_input, check_picture_and_input_from, ps2_checks, repo, run_core_checks,
    run_state_checks, scratch, CORE_LOCK,
};

use crate::save_state_slots::{SaveStateSlots, StateSlotId};
use crate::save_state_slots_core_tests::check_state_slots;
use crate::state_policy_core_tests::check_states_refused;

/// All of it, without PPSSPP's crop.
const PSP_PICTURE: (u32, u32) = (480, 272);

#[path = "own_core_state_files_checks_tests.rs"]
mod state_files_checks;
use state_files_checks::{assert_untouched, check_state_files_of_a_launch, write_foreign_states};

/// What each system's core guarantees when all runs share one session.
/// - Audio: the synths are not in the states (SNES, Atari 2600, PS1 and DS excepted), so each
///   run starts with the sound the previous one left, with run-ahead or without. That
///   run-ahead itself changes no sample is checked for every system by
///   `check_run_ahead_audio`, one session per run. The N64 has its sound in the states, but
///   fades from what was heard before one is loaded to what comes then.
/// - GBA: a load moves the start time of the four timers to at most 2^26 clocks ago (4
///   bytes each); nothing reads it for a timer that is off, and a running one is newer.
/// - GB: the test ROM has an MBC3 with a clock, which ends the state: five counters, the same
///   five latched, the Unix time and a fraction. When a second passes between two runs, 3
///   of these 26 bytes differ, 5 after a minute (measured), and no other byte of the state.
///   The GBC ROM has no clock: exact.
fn expectations(system_id: &str) -> RunAheadExpectations {
    RunAheadExpectations {
        exact_audio: matches!(system_id, "snes" | "atari2600" | "psx" | "nds"),
        state_jitter_bytes: if system_id == "gba" { 16 } else { 0 },
        clock_at_end: if system_id == "gb" { 26 } else { 0 },
        ..EXACT_RUN_AHEAD
    }
}

/// Whether the test ROM counts its boots in battery RAM (the reset check needs it).
fn counts_boots(system_id: &str, rom: &Path) -> bool {
    let has_none = matches!(
        system_id,
        "sg1000" | "atari2600" | "atari7800" | "lynx" | "psx"
    );
    !has_none && !rom.ends_with("nostyra-test.nds")
}

/// Runs `core` on `(system id, test ROM)` pairs.
fn run_suite(core: &'static CoreSpec, roms: &[(&str, &str)]) {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(core.id) {
        eprintln!("skipped: {}", how_to_get(core.id));
        return;
    }
    for &(system, file) in roms {
        run_rom(core, system, &repo(&format!("test-assets/roms/{file}")));
    }
}

fn run_rom(core: &'static CoreSpec, system: &str, rom: &Path) {
    eprintln!("{} suite: {system} {}", core.id, rom.display());
    let system = system_catalog::system(system).unwrap();
    let temp = scratch(&format!("core-suite-{}", core.id));
    let foreign = write_foreign_states(temp.path());
    let mut session = load_session(core.id, rom, temp.path());
    assert_eq!(
        config_layers::core_layer_id(&session.core_info().name),
        core.id
    );
    if core.savestates != SaveStateQuality::Deterministic {
        check_without_run_ahead(core, session, temp.path());
        assert_untouched(&foreign);
        check_state_files_of_a_launch(core, system, rom);
        return;
    }
    check_frames_and_input(&mut session);
    let run_checks = if counts_boots(system.id, rom) {
        run_core_checks
    } else {
        run_state_checks
    };
    run_checks(&mut session, temp.path(), expectations(system.id));
    assert_untouched(&foreign);
    drop(session);
    check_run_ahead_audio(|| load_session(core.id, rom, temp.path()));
    check_state_files_of_a_launch(core, system, rom);
}

/// The Dreamcast. Its test program is silent, but looks at the stick and a trigger. And the
/// PSP, whose core has no sound yet, the GameCube with a program for Dolphin, and the PS2 with
/// one for PCEE2.
fn check_without_run_ahead(core: &CoreSpec, mut session: CoreSession, dir: &Path) {
    if core.id == NOSTYRA_PSP.id {
        return check_psp(session, dir);
    }
    if core.id == NOSTYRA_GAMECUBE.id {
        check_program(&mut session);
        check_state_slots(&mut session, dir, true);
        check_states_refused(&mut session, core.savestates);
        session.reset();
        return check_program(&mut session);
    }
    if core.id == NOSTYRA_PS2.id {
        ps2_checks::boot(&mut session);
        // The graphics card shows a picture some fields later.
        ps2_checks::run(&mut session, 10);
        ps2_checks::check_picture(&mut session);
        ps2_checks::check_counter_advances(&mut session);
        check_ps2_state(&mut session, dir);
        check_states_refused(&mut session, core.savestates);
        ps2_checks::run(&mut session, 60);
        return ps2_checks::check_reset_reboots(&mut session);
    }
    check_picture_and_input_from(&mut session, 0);
    check_frames_and_input_pixels(&mut session);
    check_audio_flows(&mut session);
    check_state_slots(&mut session, dir, true);
    check_states_refused(&mut session, core.savestates);
    session.reset();
    check_frames_and_input_pixels(&mut session);
}

/// The picture comes from the graphics card whenever that is done, so the program's counter
/// has to say whether a state is right.
fn check_ps2_state(session: &mut CoreSession, dir: &Path) {
    let slots = SaveStateSlots::new(dir.into(), NOSTYRA_PS2.max_state_bytes, "nostyra-");
    let slot = StateSlotId::Numbered(1);
    slots.save(session, slot, None).unwrap();
    let saved = ps2_checks::counter(session);
    ps2_checks::run(session, 30);
    assert!(ps2_checks::counter(session) > saved + 20);
    slots.load(session, slot).unwrap();
    assert_eq!(ps2_checks::counter(session), saved);
    ps2_checks::check_picture(session);
    ps2_checks::check_counter_advances(session);
}

fn check_psp(mut session: CoreSession, dir: &Path) {
    check_picture_and_input_from(&mut session, 0);
    psp_checks::check_frames_and_input(&mut session, PSP_PICTURE);
    // The program's 16 bytes, as they are.
    psp_checks::check_memory_stick_save(dir, 16);
    check_state_slots(&mut session, dir, true);
    check_states_refused(&mut session, NOSTYRA_PSP.savestates);
    check_reset_reboots(&mut session, dir);
    psp_checks::check_frames_and_input(&mut session, PSP_PICTURE);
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

#[test]
fn runner_real_core_suite_nostyra_nds() {
    let roms = [
        ("nds", "nostyra-test.nds"),
        ("nds", "nostyra-test-save.nds"),
    ];
    run_suite(&NOSTYRA_NDS, &roms);
}

#[test]
fn runner_real_core_suite_nostyra_n64() {
    run_suite(&NOSTYRA_N64, &[("n64", "nostyra-test.z64")]);
}

#[test]
fn runner_real_core_suite_nostyra_dreamcast() {
    let files = ["gdi", "cue", "m3u"].map(|extension| format!("nostyra-test-dc.{extension}"));
    let discs = files.each_ref().map(|file| ("dreamcast", file.as_str()));
    run_suite(&NOSTYRA_DREAMCAST, &discs);
}

/// The program that Dolphin's suite runs, too. It draws the picture itself, in memory.
#[test]
fn runner_real_core_suite_nostyra_gamecube() {
    run_suite(&NOSTYRA_GAMECUBE, &[("gc", "nostyra-test.dol")]);
}

/// The disc that PCEE2's suite plays, too.
#[test]
fn runner_real_core_suite_nostyra_ps2() {
    run_suite(&NOSTYRA_PS2, &[("ps2", "nostyra-test-ps2.iso")]);
}

/// The test disc as `.iso`, and that it plays, saves and goes on in every other format that a
/// PSP game can have in the library.
#[test]
fn runner_real_core_suite_nostyra_psp() {
    run_suite(&NOSTYRA_PSP, &[("psp", "nostyra-test-psp.iso")]);
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(NOSTYRA_PSP.id) {
        return;
    }
    let dir = scratch("psp-formats");
    let iso = std::fs::read(repo("test-assets/roms/nostyra-test-psp.iso")).unwrap();
    let chd = write(dir.path(), "disc.chd", &dvd_chd(&iso, true));
    let [cso, pbp] = ["nostyra-test-psp.cso", "nostyra-test-psp/EBOOT.PBP"]
        .map(|file| repo(&format!("test-assets/roms/{file}")));
    for rom in [cso, pbp, chd] {
        eprintln!("{}", rom.display());
        let saves = scratch("psp-format-saves");
        let mut session = load_session(NOSTYRA_PSP.id, &rom, saves.path());
        psp_checks::run(&mut session, HeldInput::None, 10);
        psp_checks::check_frames_and_input(&mut session, PSP_PICTURE);
        psp_checks::check_memory_stick_save(saves.path(), 16);
        drop(session);
        check_state_files_of_a_launch(&NOSTYRA_PSP, &system_catalog::PSP, &rom);
    }
}

/// The test disc: everything with the sheet, and that it plays, saves and goes on in every
/// other format that a PS1 game can have in the library.
#[test]
fn runner_real_core_suite_nostyra_psx() {
    run_suite(&NOSTYRA_PSX, &[("psx", "nostyra-test-psx.cue")]);
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(NOSTYRA_PSX.id) {
        return;
    }
    let raw = std::fs::read(repo("test-assets/roms/nostyra-test-psx.bin")).unwrap();
    let dir = scratch("psx-formats");
    let chd = write(dir.path(), "disc.chd", &to_chd(&raw, "MODE2_RAW"));
    let pbp = eboot(&[packed_disc(&raw, None)]);
    let pbp = write(dir.path(), "disc.pbp", &pbp);
    let [bin, m3u] =
        ["bin", "m3u"].map(|e| repo(&format!("test-assets/roms/nostyra-test-psx.{e}")));
    for rom in [bin, m3u, chd, pbp] {
        eprintln!("{}", rom.display());
        check_frames_and_input(&mut load_session(NOSTYRA_PSX.id, &rom, dir.path()));
        check_state_files_of_a_launch(&NOSTYRA_PSX, &system_catalog::PSX, &rom);
    }
}
