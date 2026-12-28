//! Snapshots and switch journal with the files of the standard cores.

use super::*;
use crate::mobile_save_checkpoint::SaveFile;

#[test]
fn first_sign_in_copies_local_core_saves_without_overwriting_account_saves() {
    let root = tempfile::tempdir().unwrap();
    let local = root.path().join("local");
    let assigned = root.path().join("owner");
    fs::create_dir(&local).unwrap();
    fs::create_dir(&assigned).unwrap();
    fs::write(local.join("save.srm"), b"local card").unwrap();
    fs::write(local.join("pcsx-card2.mcd"), b"second card").unwrap();
    fs::write(local.join("content.eeprom"), b"eeprom").unwrap();
    fs::write(local.join("slot1.state"), b"local state").unwrap();
    fs::write(assigned.join("save.srm"), b"account card").unwrap();

    adopt_local_save(&local, &assigned, &root.path().join("journal")).unwrap();

    assert_eq!(
        fs::read(assigned.join("save.srm")).unwrap(),
        b"account card"
    );
    assert_eq!(
        fs::read(assigned.join("pcsx-card2.mcd")).unwrap(),
        b"second card"
    );
    assert_eq!(
        fs::read(assigned.join("content.eeprom")).unwrap(),
        b"eeprom"
    );
    assert!(!assigned.join("slot1.state").exists());
    assert!(local.join("content.eeprom").is_file());
}

#[test]
fn failed_switch_does_not_publish_stale_snapshots_on_retry() {
    let root = tempfile::tempdir().unwrap();
    let first_dir = root.path().join("first");
    let second_dir = root.path().join("second");
    fs::create_dir_all(&first_dir).unwrap();
    fs::create_dir_all(&second_dir).unwrap();
    let first = SyncUnit::game(
        "gba",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        first_dir.clone(),
    )
    .unwrap();
    let second = SyncUnit::game(
        "gba",
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        second_dir.clone(),
    )
    .unwrap();
    fs::write(first_dir.join("save.srm"), b"old-a").unwrap();
    begin_switch(root.path(), "account-a", "account-b").unwrap();
    stage(root.path(), "account-a", &first).unwrap();
    let bad_journal = journal_path(root.path(), &second);
    fs::create_dir_all(&bad_journal).unwrap();
    fs::write(bad_journal.join("needs-resave"), b"1").unwrap();
    assert!(stage(root.path(), "account-a", &second).is_err());
    recover_switch(root.path(), "account-a").unwrap();
    assert!(!has_snapshot(root.path(), "account-a", &first));
    fs::write(first_dir.join("save.srm"), b"new-a").unwrap();
    fs::remove_file(bad_journal.join("needs-resave")).unwrap();
    begin_switch(root.path(), "account-a", "account-b").unwrap();
    stage(root.path(), "account-a", &first).unwrap();
    stage(root.path(), "account-a", &second).unwrap();
    mark_prepared(root.path()).unwrap();
    // Owner is already B after a crash between owner and account writes.
    recover_switch(root.path(), "account-b").unwrap();
    fs::write(first_dir.join("save.srm"), b"b-progress").unwrap();
    assert!(restore(root.path(), "account-a", &first).unwrap());
    assert_eq!(fs::read(first_dir.join("save.srm")).unwrap(), b"new-a");
}

#[test]
fn prepared_switch_with_old_owner_rolls_back_and_new_owner_rolls_forward() {
    let root = tempfile::tempdir().unwrap();
    let save = root.path().join("save");
    fs::create_dir_all(&save).unwrap();
    let unit = SyncUnit::game(
        "gba",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        save.clone(),
    )
    .unwrap();
    fs::write(save.join("save.srm"), b"a").unwrap();
    begin_switch(root.path(), "account-a", "account-b").unwrap();
    stage(root.path(), "account-a", &unit).unwrap();
    mark_prepared(root.path()).unwrap();
    recover_switch(root.path(), "account-a").unwrap();
    assert!(!has_snapshot(root.path(), "account-a", &unit));
    begin_switch(root.path(), "account-a", "account-b").unwrap();
    stage(root.path(), "account-a", &unit).unwrap();
    mark_prepared(root.path()).unwrap();
    recover_switch(root.path(), "account-b").unwrap();
    assert!(has_snapshot(root.path(), "account-a", &unit));
    assert!(read_switch(root.path()).unwrap().is_none());
}
#[test]
fn pending_save_survives_two_account_switches_and_empty_files() {
    let root = tempfile::tempdir().unwrap();
    let save = root.path().join("saves");
    fs::create_dir_all(&save).unwrap();
    let unit = SyncUnit::game(
        "gba",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        save.clone(),
    )
    .unwrap();
    fs::write(save.join("save.srm"), b"pending-a").unwrap();
    snapshot(root.path(), "account-a", &unit).unwrap();
    fs::write(save.join("save.srm"), b"cloud-b").unwrap();
    fs::write(save.join("rtc.bin"), b"clock-b").unwrap();
    snapshot(root.path(), "account-b", &unit).unwrap();
    // A stale snapshot must not be overwritten by B's files.
    snapshot(root.path(), "account-a", &unit).unwrap();
    assert!(restore(root.path(), "account-a", &unit).unwrap());
    assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"pending-a");
    assert!(!save.join("rtc.bin").exists());
    assert!(restore(root.path(), "account-b", &unit).unwrap());
    assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"cloud-b");
    assert_eq!(fs::read(save.join("rtc.bin")).unwrap(), b"clock-b");
}

#[test]
fn restore_can_repeat_after_checkpoint_committed_before_snapshot_removal() {
    let root = tempfile::tempdir().unwrap();
    let save = root.path().join("saves");
    fs::create_dir_all(&save).unwrap();
    let unit = SyncUnit::game(
        "gba",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        save.clone(),
    )
    .unwrap();
    fs::write(save.join("save.srm"), b"pending-a").unwrap();
    snapshot(root.path(), "account-a", &unit).unwrap();
    fs::write(save.join("save.srm"), b"cloud-b").unwrap();
    // Simulate process death after the file transaction but before snapshot deletion.
    super::super::mobile_save_checkpoint::checkpoint(
        &save,
        &journal_path(root.path(), &unit),
        &[
            SaveFile::new("save.srm", b"pending-a"),
            SaveFile {
                name: "rtc.bin",
                bytes: None,
                modified_ms: None,
            },
        ],
    )
    .unwrap();
    assert!(has_snapshot(root.path(), "account-a", &unit));
    assert!(restore(root.path(), "account-a", &unit).unwrap());
    assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"pending-a");
    assert!(!has_snapshot(root.path(), "account-a", &unit));
}
