//! Account changes with the files of our cores: the SNES clock, NES mirrors, Lynx states.

use std::time::{Duration, SystemTime};

use super::*;
use crate::mobile_save_checkpoint::{checkpoint, recover, SaveFile};
use ipc_protocol::battery_save_source;
use system_catalog::{GBA, LYNX, PSP, PSX};

const SHA1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const MIRROR: &str = "content.eeprom256";

fn put(dir: &Path, name: &str, bytes: &[u8], minute: u64) {
    fs::write(dir.join(name), bytes).unwrap();
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + 60 * minute);
    let file = fs::File::options().write(true).open(dir.join(name));
    file.unwrap().set_modified(time).unwrap();
}

fn names(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).unwrap();
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn shared_unit(root: &Path) -> (SyncUnit, PathBuf) {
    let dir = root.join("saves");
    fs::create_dir(&dir).unwrap();
    let unit = SyncUnit::game("nes", SHA1, dir.clone()).unwrap();
    (unit, dir)
}

#[test]
fn mobile_account_switch_keeps_own_core_files_apart() {
    let root = tempfile::tempdir().unwrap();
    let (unit, dir) = shared_unit(root.path());
    // A: the mirror is older than save.srm. B: another mirror, no clock.
    put(&dir, "save.srm", &[1; 256], 9);
    put(&dir, MIRROR, &[2; 256], 5);
    put(&dir, "rtc.nostyra.bin", b"clock a", 9);
    put(&dir, "nostyra-slot1.state", b"shared", 9);
    snapshot(root.path(), "account-a", &unit).unwrap();
    for name in [MIRROR, "rtc.nostyra.bin"] {
        fs::remove_file(dir.join(name)).unwrap();
    }
    put(&dir, "save.srm", &[3; 256], 20);
    put(&dir, "Old name.eeprom128", &[4; 128], 21);
    snapshot(root.path(), "account-b", &unit).unwrap();

    assert!(restore(root.path(), "account-a", &unit).unwrap());
    let a = [MIRROR, "nostyra-slot1.state", "rtc.nostyra.bin", "save.srm"];
    assert_eq!(names(&dir), a);
    assert_eq!(fs::read(dir.join("rtc.nostyra.bin")).unwrap(), b"clock a");
    let found = battery_save_source(&dir, "save.srm", "eeprom", 256).unwrap();
    assert_eq!(found.save.unwrap(), (dir.join("save.srm"), vec![1; 256]));

    assert!(restore(root.path(), "account-b", &unit).unwrap());
    let b = ["Old name.eeprom128", "nostyra-slot1.state", "save.srm"];
    assert_eq!(names(&dir), b);
    assert_eq!(fs::read(dir.join("save.srm")).unwrap(), [3; 256]);
}

#[test]
fn mobile_snapshot_of_an_older_app_removes_no_file() {
    let root = tempfile::tempdir().unwrap();
    let (unit, dir) = shared_unit(root.path());
    put(&dir, "save.srm", b"b", 1);
    put(&dir, "rtc.bin", b"b clock", 1);
    put(&dir, MIRROR, &[2; 256], 1);
    put(&dir, "rtc.nostyra.bin", b"clock", 1);
    let path = snapshot_path(root.path(), "account-a", &unit);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, r#"{"sram":[97],"rtc":null}"#).unwrap();
    assert!(restore(root.path(), "account-a", &unit).unwrap());
    assert_eq!(names(&dir), [MIRROR, "rtc.nostyra.bin", "save.srm"]);
    assert_eq!(fs::read(dir.join("save.srm")).unwrap(), b"a");
    assert_eq!(fs::read(dir.join(MIRROR)).unwrap(), [2; 256]);
}

#[test]
fn mobile_interrupted_restore_brings_every_file_back() {
    let root = tempfile::tempdir().unwrap();
    let (unit, dir) = shared_unit(root.path());
    put(&dir, "save.srm", b"a", 1);
    put(&dir, "rtc.nostyra.bin", b"clock a", 1);
    snapshot(root.path(), "account-a", &unit).unwrap();
    put(&dir, "save.srm", b"b", 2);
    fs::remove_file(dir.join("rtc.nostyra.bin")).unwrap();
    put(&dir, MIRROR, &[4; 256], 2);
    // The new clock cannot be written: B's saves must come back whole.
    fs::create_dir(dir.join("rtc.nostyra.bin.tmp")).unwrap();
    assert!(restore(root.path(), "account-a", &unit).is_err());
    fs::remove_dir(dir.join("rtc.nostyra.bin.tmp")).unwrap();
    assert!(has_snapshot(root.path(), "account-a", &unit));
    assert!(recover(&dir, &journal_path(root.path(), &unit)).unwrap());
    assert_eq!(names(&dir), [MIRROR, "save.srm"]);
    assert_eq!(fs::read(dir.join("save.srm")).unwrap(), b"b");
    // The next try finishes.
    assert!(restore(root.path(), "account-a", &unit).unwrap());
    assert_eq!(names(&dir), ["rtc.nostyra.bin", "save.srm"]);
}

#[test]
fn mobile_first_sign_in_adopts_own_core_states() {
    let root = tempfile::tempdir().unwrap();
    let local = root.path().join("local");
    let assigned = root.path().join("owner");
    fs::create_dir(&local).unwrap();
    for name in [
        "nostyra-slot1.state",
        "nostyra-slot1.json",
        "slot1.state",
        "nostyra-auto.state",
        "auto.state",
        "content.eeprom.before-import-nostyra_lynx",
    ] {
        fs::write(local.join(name), name).unwrap();
    }
    adopt_local_save(&local, &assigned, &root.path().join("journal")).unwrap();
    let adopted = [
        "nostyra-auto.state",
        "nostyra-slot1.json",
        "nostyra-slot1.state",
    ];
    assert_eq!(names(&assigned), adopted);
    assert_eq!(names(&local).len(), 6, "copied, not moved");
}

#[test]
fn mobile_first_sign_in_adopts_whole_saves_of_a_memory_stick() {
    let root = tempfile::tempdir().unwrap();
    let (local, assigned) = (root.path().join("local"), root.path().join("owner"));
    let adopt = || adopt_local_save(&local, &assigned, &root.path().join("journal"));
    let (data, sfo) = (
        "PSP/SAVEDATA/ULUS1/DATA.BIN",
        "PSP/SAVEDATA/ULUS1/PARAM.SFO",
    );
    fs::create_dir_all(local.join("PSP/SAVEDATA/ULUS1")).unwrap();
    fs::write(local.join(data), b"data").unwrap();
    fs::write(local.join(sfo), b"sfo").unwrap();
    // The core has not put all files in their places yet.
    fs::write(local.join("complete.nostyra.tmp"), b"").unwrap();
    assert!(adopt().is_err());
    assert!(!assigned.exists());
    fs::remove_file(local.join("complete.nostyra.tmp")).unwrap();

    fs::write(local.join("nostyra-slot1.state"), b"state").unwrap();
    let copy = "PSP%2FSAVEDATA%2FULUS1%2FDATA.BIN.before-import-nostyra_psp";
    fs::write(local.join(copy), b"old").unwrap();
    adopt().unwrap();
    assert_eq!(names(&assigned), ["PSP", "nostyra-slot1.state"]);
    assert_eq!(fs::read(assigned.join(data)).unwrap(), b"data");
    assert_eq!(fs::read(assigned.join(sfo)).unwrap(), b"sfo");
    assert_eq!(fs::read(local.join(data)).unwrap(), b"data", "copied");
}

#[test]
fn mobile_lynx_journal_is_per_account() {
    let root = tempfile::tempdir().unwrap();
    let dir = |system, account| checkpoint_dir(root.path(), system, SHA1, account);
    for system in [LYNX.id, PSX.id, PSP.id] {
        assert_ne!(dir(system, "a"), dir(system, "b"), "{system}");
    }
    assert_eq!(
        dir(GBA.id, "a"),
        dir(GBA.id, "b"),
        "one folder, one journal"
    );

    // A's interrupted checkpoint must not be put into B's folder.
    let (journal_a, journal_b) = (dir(LYNX.id, "a"), dir(LYNX.id, "b"));
    let (a, b) = (root.path().join("a"), root.path().join("b"));
    let eeprom = |byte| [byte; 128];
    for (save, journal, byte) in [(&a, &journal_a, 1), (&b, &journal_b, 2)] {
        let bytes = eeprom(byte);
        checkpoint(save, journal, &[SaveFile::new("content.eeprom", &bytes)]).unwrap();
    }
    fs::create_dir(a.join("content.eeprom.tmp")).unwrap();
    let new = [SaveFile::new("content.eeprom", b"new")];
    assert!(checkpoint(&a, &journal_a, &new).is_err());
    fs::remove_dir(a.join("content.eeprom.tmp")).unwrap();
    assert!(!recover(&b, &journal_b).unwrap());
    assert_eq!(fs::read(b.join("content.eeprom")).unwrap(), eeprom(2));
    assert!(recover(&a, &journal_a).unwrap());
    assert_eq!(fs::read(a.join("content.eeprom")).unwrap(), eeprom(1));
}
