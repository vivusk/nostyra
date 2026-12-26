//! Whole saves of a memory stick or none, also after an interruption.

#![allow(clippy::unwrap_used)] // test code: panics are the failure signal

use super::*;
use crate::{backup_before_core_switch, CoreSwitchBackup, INTERRUPTED_STICK_WRITES};

const DEFAULT: &str = "old_core";
const NEW: &str = "new_core";
const DATA: &str = "PSP/SAVEDATA/GAME1/DATA.BIN";
const SFO: &str = "PSP/SAVEDATA/GAME1/PARAM.SFO";

fn write(dir: &Path, path: &str, text: &str) {
    let path = dir.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn read(dir: &Path, path: &str) -> Option<String> {
    fs::read_to_string(dir.join(path)).ok()
}

fn copy_of(path: &str, core: &str) -> String {
    format!("{}.before-import-{core}", path.replace('/', "%2F"))
}

fn try_open(dir: &Path, core: &str) -> io::Result<CoreSwitchBackup> {
    let other = if core == DEFAULT { NEW } else { DEFAULT };
    backup_before_core_switch(dir, core, DEFAULT, &[other], None)
}

/// `core` is about to be loaded. Returns the names of the copies made now.
fn open(dir: &Path, core: &str) -> Vec<String> {
    let name = |path: PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
    let copies = try_open(dir, core).unwrap().copies;
    let mut names: Vec<String> = copies.into_iter().map(name).collect();
    names.sort();
    names
}

/// Everything directly in the folder but the stick, sorted.
fn beside_the_stick(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<String> = names
        .filter(|name| !name.eq_ignore_ascii_case("PSP"))
        .collect();
    names.sort();
    names
}

#[test]
fn every_save_is_copied_once_for_each_core() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let own = "PSP/GAME/NOSTYRA/save/1.dat";
    for path in [DATA, SFO, own] {
        write(dir, path, "old");
    }
    write(dir, "PSP/GAME/ULUS10041/PARAM.SFO", "an add-on");
    write(dir, "PSP/SYSTEM/ppsspp.ini", "settings");
    assert!(open(dir, DEFAULT).is_empty(), "never switched");
    let copies = |core| [own, DATA, SFO].map(|path| copy_of(path, core));
    assert_eq!(open(dir, NEW), copies(NEW));
    for path in [DATA, SFO, own] {
        write(dir, path, "new");
    }
    assert!(open(dir, NEW).is_empty(), "once");
    assert_eq!(open(dir, DEFAULT), copies(DEFAULT));
    assert!(open(dir, DEFAULT).is_empty(), "once");
    for (core, text) in [(NEW, "old"), (DEFAULT, "new")] {
        for copy in copies(core) {
            assert_eq!(read(dir, &copy).as_deref(), Some(text), "{copy}");
        }
    }
    assert_eq!(beside_the_stick(dir).len(), 6, "no marker, no rest");
}

#[test]
fn a_new_save_is_copied_later_but_an_old_one_gets_no_more_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assert!(open(dir, NEW).is_empty());
    assert_eq!(beside_the_stick(dir), ["no-save.before-import-new_core"]);
    write(dir, DATA, "1");
    let copy = copy_of(DATA, NEW);
    assert_eq!(open(dir, NEW), [copy.as_str()]);
    // The copy is of another moment than this file.
    write(dir, SFO, "2");
    write(dir, DATA, "2");
    let second = "PSP/SAVEDATA/GAME2/DATA.BIN";
    write(dir, second, "2");
    assert_eq!(open(dir, NEW), [copy_of(second, NEW)]);
    assert_eq!(read(dir, &copy).unwrap(), "1");
    assert_eq!(read(dir, &copy_of(SFO, NEW)), None);
}

/// Where the computer tells small from large letters, the copy must still be found, and
/// where it does not, a second one would overwrite the first.
#[test]
fn a_save_with_letters_of_another_size_has_its_copy_already() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write(dir, "psp/savedata/game1/data.bin", "new");
    write(dir, &copy_of(DATA, NEW), "old");
    assert!(open(dir, NEW).is_empty());
    assert_eq!(beside_the_stick(dir), [copy_of(DATA, NEW)]);
    assert_eq!(read(dir, &copy_of(DATA, NEW)).unwrap(), "old");
}

#[test]
fn an_attempt_that_stopped_while_copying_is_done_again() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write(dir, DATA, "whole");
    write(dir, SFO, "whole");
    let gone = copy_of("PSP/SAVEDATA/GAME1/GONE.BIN", NEW);
    for copy in [copy_of(DATA, NEW), gone] {
        write(dir, &format!("{copy}.tmp"), "ha");
    }
    let copies = [DATA, SFO].map(|path| copy_of(path, NEW));
    assert!(try_open(dir, NEW).unwrap().first_start);
    assert_eq!(beside_the_stick(dir), copies);
    for copy in copies {
        assert_eq!(read(dir, &copy).unwrap(), "whole");
    }
}

/// The copies were complete, but only some had their names. The save has changed since.
#[test]
fn an_attempt_that_stopped_while_renaming_is_finished() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write(dir, DATA, "new");
    write(dir, SFO, "new");
    write(dir, &copy_of(DATA, NEW), "old");
    write(dir, &format!("{}.tmp", copy_of(SFO, NEW)), "old");
    assert_eq!(open(dir, NEW), [copy_of(SFO, NEW)]);
    assert_eq!(
        beside_the_stick(dir),
        [DATA, SFO].map(|path| copy_of(path, NEW))
    );
    assert_eq!(read(dir, &copy_of(SFO, NEW)).unwrap(), "old");
    assert!(open(dir, NEW).is_empty());
}

/// One file of a save cannot be copied: nothing of the save is, the others are.
#[test]
fn a_save_that_cannot_be_copied_as_a_whole_is_not_copied() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    // `%2F` is longer than `/`: the names fit where they are, but not beside the stick.
    let long = format!("PSP/SAVEDATA/LONG/{}", "x".repeat(230));
    write(dir, &long, "1");
    write(dir, "PSP/SAVEDATA/LONG/A", "1");
    write(dir, DATA, "1");
    assert!(try_open(dir, NEW).is_err());
    assert_eq!(beside_the_stick(dir), [copy_of(DATA, NEW)]);
    assert!(try_open(dir, NEW).is_err(), "and is not forgotten");
    fs::remove_file(dir.join(long)).unwrap();
    assert_eq!(open(dir, NEW), [copy_of("PSP/SAVEDATA/LONG/A", NEW)]);
}

/// The longest path of our core (127 bytes, nine parts) with the longest ending.
#[test]
fn every_name_that_our_core_can_write_fits() {
    let path = format!("PSP/SAVEDATA/A/B/C/D/E/F/{}", "x".repeat(102));
    assert_eq!((path.len(), path.split('/').count()), (127, 9));
    let suffix =
        crate::core_switch_plan::copy_suffix("nostyra_psp", Some("google_drive-0123456789abcdef"));
    assert!(copy_name(&path).len() + suffix.len() + TEMPORARY.len() <= 255);
}

#[test]
fn a_half_written_save_is_left_out_until_it_is_finished() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let [core, web] = INTERRUPTED_STICK_WRITES;
    let whole = "PSP/SAVEDATA/GAME2/DATA.BIN";
    write(dir, DATA, "new");
    write(dir, SFO, "old");
    write(dir, whole, "whole");
    let draft = format!("{SFO}.nostyra.tmp");
    write(dir, &draft, "new");
    write(dir, core, "...");
    assert!(try_open(dir, NEW).is_err());
    assert_eq!(beside_the_stick(dir), [&copy_of(whole, NEW), core]);
    // The core has finished it.
    fs::rename(dir.join(draft), dir.join(SFO)).unwrap();
    fs::remove_file(dir.join(core)).unwrap();
    assert_eq!(open(dir, NEW), [DATA, SFO].map(|path| copy_of(path, NEW)));

    // The page's journal can be about any save.
    write(dir, web, "...");
    assert!(try_open(dir, DEFAULT).is_err());
    fs::remove_file(dir.join(web)).unwrap();
    assert_eq!(open(dir, DEFAULT).len(), 3);
}

/// The core was interrupted before it had touched the old files.
#[test]
fn a_save_with_drafts_only_is_whole_without_them() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write(dir, DATA, "old");
    write(dir, &format!("{DATA}.nostyra.tmp"), "ne");
    assert_eq!(open(dir, NEW), [copy_of(DATA, NEW)]);
}

#[cfg(unix)]
#[test]
fn links_are_not_followed() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("saves");
    let outside = temp.path().join("outside");
    write(&outside, "SECRET", "x");
    write(&dir, DATA, "1");
    symlink(outside.join("SECRET"), dir.join("PSP/SAVEDATA/GAME1/LINK")).unwrap();
    symlink(&outside, dir.join("PSP/SAVEDATA/LINKED")).unwrap();
    symlink(&dir, dir.join("PSP/SAVEDATA/GAME1/ROUND")).unwrap();
    assert_eq!(open(&dir, NEW), [copy_of(DATA, NEW)]);
}

#[test]
fn the_path_can_be_read_back_from_the_name() {
    assert_eq!(
        copy_name("PSP/SAVEDATA/X/%83Z 5%25.DAT"),
        "PSP%2FSAVEDATA%2FX%2F%83Z 5%2525.DAT"
    );
    let mut paths = vec![String::new()];
    for _ in 0..6 {
        let longer = paths
            .iter()
            .flat_map(|path| ["", "/", "%", "2", "5", "F"].map(|part| format!("{path}{part}")));
        paths = longer.collect();
        for path in &paths {
            let name = copy_name(path);
            assert!(!name.contains('/'));
            assert_eq!(&stick_path(&name), path);
        }
    }
}
