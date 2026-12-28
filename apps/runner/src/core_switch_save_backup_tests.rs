//! The backup step with the registry's cores: which files, once, and what the player
//! reads.

#![allow(clippy::unwrap_used)] // test code: panics are the failure signal

use std::fs;
use std::path::Path;

use system_catalog::{CoreSpec, NOSTYRA_SNES, SNES, SNES9X};

use super::*;
use crate::runner_real_core_suite::scratch;

fn paths(core: &'static CoreSpec, data: &Path) -> RunnerDataPaths {
    let game = (&SNES, core);
    RunnerDataPaths::resolve(Some(data), Path::new("Game.sfc"), game, Some("ab12")).unwrap()
}

#[test]
fn each_core_copies_the_save_once_and_the_player_is_told() {
    let data = scratch("switch-backup");
    let (own, default) = (
        paths(&NOSTYRA_SNES, data.path()),
        paths(&SNES9X, data.path()),
    );
    fs::write(&own.sram_file, b"snes9x").unwrap();
    assert_eq!(back_up(&default), None, "never switched");
    let told = |core: &CoreSpec| {
        let core = core.display_name;
        Some(format!("In-game save backed up before switching to {core}"))
    };
    assert_eq!(back_up(&own), told(&NOSTYRA_SNES));
    fs::write(&own.sram_file, b"nostyra").unwrap();
    assert_eq!(back_up(&own), None, "once");
    assert_eq!(
        back_up(&default),
        told(&SNES9X),
        "back to the standard core"
    );
    let copy = |id: &str| {
        let name = format!("save.srm.before-import-{id}");
        fs::read(own.saves_dir.join(name)).unwrap()
    };
    assert_eq!(copy(NOSTYRA_SNES.id), b"snes9x");
    assert_eq!(copy(SNES9X.id), b"nostyra");
}

#[test]
fn a_game_without_a_save_is_no_news() {
    let data = scratch("switch-backup-none");
    let own = paths(&NOSTYRA_SNES, data.path());
    assert_eq!(back_up(&own), None);
    let marker = own.saves_dir.join("no-save.before-import-nostyra_snes");
    assert!(marker.is_file());
    // The second start copies what the core itself has saved since.
    fs::write(&own.sram_file, b"nostyra").unwrap();
    assert_eq!(back_up(&own).unwrap(), "In-game save backed up");
}

#[test]
fn a_failed_copy_is_reported_and_tried_again() {
    let data = scratch("switch-backup-fails");
    let own = paths(&NOSTYRA_SNES, data.path());
    fs::write(&own.sram_file, b"save").unwrap();
    let copy = own.saves_dir.join("save.srm.before-import-nostyra_snes");
    fs::create_dir(&copy).unwrap(); // a file cannot replace a folder
    let failed = back_up(&own).unwrap();
    assert_eq!(failed, "The in-game save could not be backed up");
    assert_eq!(fs::read(&own.sram_file).unwrap(), b"save");
    fs::remove_dir(&copy).unwrap();
    // The core may have changed the save since: not called one from before its first use.
    assert_eq!(back_up(&own).unwrap(), "In-game save backed up");
    assert_eq!(fs::read(&copy).unwrap(), b"save");
}
