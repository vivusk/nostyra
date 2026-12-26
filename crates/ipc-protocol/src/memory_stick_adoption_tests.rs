//! The saves of a stick go into another folder whole, also after an interruption.

#![allow(clippy::unwrap_used)] // test code: panics are the failure signal

use std::path::PathBuf;
use std::time::Duration;

use super::*;

const DATA: &str = "PSP/SAVEDATA/GAME1/DATA.BIN";
const SFO: &str = "PSP/SAVEDATA/GAME1/PARAM.SFO";
const ICON: &str = "PSP/SAVEDATA/GAME1/ICON0.PNG";
const OWN: &str = "PSP/GAME/NOSTYRA/saves/1.dat";

/// `minute`: when the file was written.
fn write(dir: &Path, path: &str, text: &str, minute: u64) {
    let path = dir.join(path);
    make_parent(&path).unwrap();
    fs::write(&path, text).unwrap();
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + 60 * minute);
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(time).unwrap();
}

fn read(dir: &Path, path: &str) -> Option<String> {
    fs::read_to_string(dir.join(path)).ok()
}

/// The folders of the phone and of the account, with one save on the phone.
fn sticks() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let (from, to) = (temp.path().join("local"), temp.path().join("account"));
    write(&from, DATA, "data", 1);
    write(&from, SFO, "sfo", 1);
    (temp, from, to)
}

#[test]
fn only_the_saves_are_copied_with_their_times() {
    let (_temp, from, to) = sticks();
    write(&from, OWN, "own", 2);
    let others = [
        "PSP/GAME/GAME1/ADDON.EDAT",
        "PSP/SYSTEM/x.ini",
        "PSP/SAVEDATA/GAME1/DATA.BIN.nostyra.tmp",
        "save.srm",
    ];
    for path in others {
        write(&from, path, "no save", 1);
    }
    adopt_stick_saves(&from, &to).unwrap();
    for (path, text) in [(DATA, "data"), (SFO, "sfo"), (OWN, "own")] {
        assert_eq!(read(&to, path).as_deref(), Some(text));
        assert_eq!(read(&from, path).as_deref(), Some(text), "it stays there");
        let time = |dir: &Path| fs::metadata(dir.join(path)).unwrap().modified().unwrap();
        assert_eq!(time(&to), time(&from));
    }
    for path in others {
        assert_eq!(read(&to, path), None, "{path}");
    }
    assert_eq!(fs::read_dir(&to).unwrap().count(), 1, "only the stick");
}

#[test]
fn without_saves_no_folder_is_made() {
    let temp = tempfile::tempdir().unwrap();
    let (from, to) = (temp.path().join("local"), temp.path().join("account"));
    adopt_stick_saves(&from, &to).unwrap();
    write(&from, "save.srm", "no stick", 1);
    adopt_stick_saves(&from, &to).unwrap();
    assert!(!to.exists());
}

/// An attempt was interrupted, and the player went on with the local save.
#[test]
fn a_copy_of_an_earlier_attempt_is_replaced_by_a_newer_save_only() {
    let (_temp, from, to) = sticks();
    write(&from, ICON, "icon", 1);
    adopt_stick_saves(&from, &to).unwrap();
    fs::remove_file(from.join(ICON)).unwrap();
    write(&from, SFO, "newer sfo", 5);
    adopt_stick_saves(&from, &to).unwrap();
    assert_eq!(read(&to, SFO).as_deref(), Some("newer sfo"));
    assert_eq!(read(&to, DATA).as_deref(), Some("data"));
    assert_eq!(read(&to, ICON), None, "no file of the old save beside it");

    write(&to, SFO, "of the account", 9);
    adopt_stick_saves(&from, &to).unwrap();
    assert_eq!(read(&to, SFO).as_deref(), Some("of the account"));
}

#[test]
fn an_interrupted_attempt_starts_over() {
    let (_temp, from, to) = sticks();
    // Killed while it copied, and with the old save already set aside.
    write(&to, &format!("{COPIES}/new/{DATA}"), "da", 1);
    write(&to, &format!("{COPIES}/new/{ICON}"), "of long ago", 1);
    write(&to, &format!("{COPIES}/old/{DATA}"), "old", 0);
    adopt_stick_saves(&from, &to).unwrap();
    assert_eq!(read(&to, DATA).as_deref(), Some("data"));
    assert_eq!(read(&to, SFO).as_deref(), Some("sfo"));
    assert_eq!(read(&to, ICON), None);
    assert!(!to.join(COPIES).exists());
}

#[cfg(unix)]
#[test]
fn a_save_that_cannot_be_copied_whole_is_not_there() {
    use std::os::unix::fs::PermissionsExt;
    let (_temp, from, to) = sticks();
    let lock = |mode| fs::set_permissions(from.join(SFO), fs::Permissions::from_mode(mode));
    lock(0o000).unwrap();
    if fs::read(from.join(SFO)).is_ok() {
        return; // root reads everything
    }
    assert!(adopt_stick_saves(&from, &to).is_err());
    assert_eq!(read(&to, DATA), None);
    lock(0o600).unwrap();
    adopt_stick_saves(&from, &to).unwrap();
    assert_eq!(read(&to, SFO).as_deref(), Some("sfo"));
}
