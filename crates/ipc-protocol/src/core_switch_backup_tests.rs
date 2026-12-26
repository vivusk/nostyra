//! When a core change leaves copies, and which.

#![allow(clippy::unwrap_used)] // test code: panics are the failure signal
use super::*;
use crate::shared_data_paths::{
    CONTENT_EEPROM_FILE_NAME, OWN_CLOCK_FILE_NAME, RTC_FILE_NAME, SRAM_FILE_NAME,
};

const DEFAULT: &str = "old_core";
const NEW: &str = "new_core";

fn names(dir: &Path) -> Vec<String> {
    file_names(dir).unwrap()
}

fn made(paths: Vec<PathBuf>) -> Vec<String> {
    let name = |path: PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
    paths.into_iter().map(name).collect()
}

/// `core` is about to be loaded.
fn open(dir: &Path, core: &str, account: Option<&str>) -> Vec<String> {
    let other = if core == DEFAULT { NEW } else { DEFAULT };
    let backup = backup_before_core_switch(dir, core, DEFAULT, &[other], account);
    made(backup.unwrap().copies)
}

fn write(dir: &Path, name: &str, text: &str) {
    fs::write(dir.join(name), text).unwrap();
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

#[test]
fn staying_with_the_default_core_leaves_no_file() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assert!(open(dir, DEFAULT, None).is_empty());
    let there = [
        SRAM_FILE_NAME,
        "save.srm.bak",
        "save.srm.before-import-blastem",
        "save.srm.before-import-blastem-new_core-x",
        "save.srm.before-import-older",
        "save.srm.before-import-20261224-101500",
        "slot1.state",
    ];
    for name in there {
        write(dir, name, "x");
    }
    let before = names(dir);
    assert!(open(dir, DEFAULT, None).is_empty());
    assert_eq!(names(dir), before);
    let missing = dir.join("no-such-folder");
    assert!(open(&missing, DEFAULT, None).is_empty());
}

#[test]
fn each_core_gets_one_copy_of_every_save_file_at_its_first_start() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let saves = [
        "Game.eeprom256",
        "NSTY-00001.A1.bin",
        "NSTY-00001.D1.bin",
        CONTENT_EEPROM_FILE_NAME,
        RTC_FILE_NAME,
        OWN_CLOCK_FILE_NAME,
        SRAM_FILE_NAME,
    ];
    for name in saves {
        write(dir, name, "old progress");
    }
    write(dir, "slot1.state", "state");
    write(dir, "._Game.eeprom256", "not a save");
    let copies = |core: &str| saves.map(|name| format!("{name}.before-import-{core}"));
    assert_eq!(open(dir, NEW, None), copies(NEW));
    for name in saves {
        write(dir, name, "new progress");
    }
    assert!(open(dir, NEW, None).is_empty(), "only the first time");
    assert_eq!(open(dir, DEFAULT, None), copies(DEFAULT));
    assert!(open(dir, DEFAULT, None).is_empty());
    for (core, text) in [(NEW, "old progress"), (DEFAULT, "new progress")] {
        for copy in copies(core) {
            assert_eq!(read(dir, &copy), text, "{copy}");
        }
    }
    assert_eq!(names(dir).len(), 3 * saves.len() + 2, "and nothing else");
}

#[test]
fn a_game_without_a_save_is_marked_so_that_the_way_back_is_covered() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assert!(open(dir, NEW, None).is_empty());
    assert_eq!(names(dir), ["no-save.before-import-new_core"]);
    assert!(open(dir, NEW, None).is_empty());
    assert_eq!(names(dir).len(), 1);
    write(dir, CONTENT_EEPROM_FILE_NAME, "from the new core");
    let copy = "content.eeprom.before-import-old_core";
    assert_eq!(open(dir, DEFAULT, None), [copy]);
    assert_eq!(read(dir, copy), "from the new core");
}

/// The new core was only looked at; then the player went on with the default one.
#[test]
fn progress_made_after_an_empty_first_start_is_still_copied() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    open(dir, NEW, None);
    write(dir, SRAM_FILE_NAME, "40 hours");
    assert_eq!(open(dir, NEW, None), ["save.srm.before-import-new_core"]);
}

#[test]
fn accounts_sharing_a_folder_have_copies_of_their_own() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for account in ["a", "b"] {
        write(dir, SRAM_FILE_NAME, account);
        assert!(open(dir, DEFAULT, Some(account)).is_empty(), "{account}");
        let copy = format!("save.srm.before-import-new_core-{account}");
        assert_eq!(open(dir, NEW, Some(account)), [copy.as_str()]);
        assert_eq!(read(dir, &copy), account);
        let back = format!("save.srm.before-import-old_core-{account}");
        assert_eq!(open(dir, DEFAULT, Some(account)), [back]);
    }
    assert!(
        open(dir, DEFAULT, None).is_empty(),
        "no account: not marked"
    );
}

/// The first sign-in keeps the shared folder in use for the new account.
#[test]
fn a_core_change_after_the_first_sign_in_is_covered() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    open(dir, NEW, None);
    write(dir, SRAM_FILE_NAME, "from the new core");
    let copy = "save.srm.before-import-old_core-a";
    assert_eq!(open(dir, DEFAULT, Some("a")), [copy]);
    assert_eq!(read(dir, copy), "from the new core");
    assert!(open(dir, DEFAULT, Some("a")).is_empty(), "only once");

    // The core's own copies from before the sign-in are not the account's.
    let backup = backup_before_core_switch(dir, NEW, DEFAULT, &[DEFAULT], Some("a")).unwrap();
    assert!(backup.first_start);
    assert_eq!(made(backup.copies), ["save.srm.before-import-new_core-a"]);
}

/// One file cannot be copied: the others are, and the next start tries again.
#[test]
fn an_error_does_not_stop_the_other_copies() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write(dir, RTC_FILE_NAME, "clock");
    write(dir, SRAM_FILE_NAME, "save");
    // A folder where the temporary file of the first copy should go.
    let blocker = dir.join("rtc.bin.before-import-new_core.tmp");
    fs::create_dir(&blocker).unwrap();
    assert!(backup_before_core_switch(dir, NEW, DEFAULT, &[DEFAULT], None).is_err());
    assert_eq!(read(dir, "save.srm.before-import-new_core"), "save");
    assert!(!dir.join("rtc.bin.before-import-new_core").exists());
    fs::remove_dir(&blocker).unwrap();
    assert_eq!(open(dir, NEW, None), ["rtc.bin.before-import-new_core"]);
}

/// The only save cannot be copied and the core is started all the same: the way back is
/// still backed up, and the later copy is not called one from before the first start.
#[test]
fn a_core_started_after_a_failed_copy_counts_as_started() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let backup = |core, other| backup_before_core_switch(dir, core, DEFAULT, &[other], None);
    write(dir, SRAM_FILE_NAME, "old progress");
    let blocker = dir.join("save.srm.before-import-new_core.tmp");
    fs::create_dir(&blocker).unwrap();
    assert!(backup(NEW, DEFAULT).is_err());
    assert_eq!(
        names(dir),
        ["no-save.before-import-new_core", SRAM_FILE_NAME]
    );
    write(dir, SRAM_FILE_NAME, "new progress");
    let back = backup(DEFAULT, NEW).unwrap();
    assert!(back.first_start);
    assert_eq!(made(back.copies), ["save.srm.before-import-old_core"]);
    assert_eq!(read(dir, "save.srm.before-import-old_core"), "new progress");
    fs::remove_dir(&blocker).unwrap();
    let again = backup(NEW, DEFAULT).unwrap();
    assert!(!again.first_start);
    assert_eq!(made(again.copies), ["save.srm.before-import-new_core"]);
}
