use super::*;
use crate::cloud_provider_factory::cloud_config;
use crate::cloud_unit_guard::{game_sync_units, mobile_save_dir};
use crate::commands::game_data_target::GameDataTarget;
use std::fs;

fn drive() -> OwnerBinding {
    OwnerBinding {
        provider: CloudProviderId::GoogleDrive,
        id: "a".into(),
        label: "test@example.invalid".into(),
        uri: None,
    }
}
fn folder(id: &str) -> OwnerBinding {
    // Host config layers accept only absolute paths. Android accepts SAF tree URIs.
    let uri = tempfile::tempdir()
        .unwrap()
        .path()
        .join(id)
        .to_string_lossy()
        .into_owned();
    OwnerBinding {
        provider: CloudProviderId::LocalFolder,
        id: id.into(),
        label: id.into(),
        uri: Some(uri),
    }
}
fn game(system: &str) -> (Connection, GameDataTarget) {
    let mut db = storage_db::open_in_memory_database().unwrap();
    let folder = storage_db::add_library_folder(&db, "content://a", 0).unwrap();
    let game = storage_db::ScannedGame {
        platform_id: system.into(),
        folder_id: folder.id,
        rom_path: "content://a/game".into(),
        file_size: 32,
        file_mtime_ns: 0,
        crc32: "AAAAAAAA".into(),
        sha1: "A".repeat(40),
        title: "Game".into(),
        region: None,
        dat_name: None,
        metadata: None,
        serial: None,
    };
    storage_db::apply_scan_results(&mut db, &[], &[game], 1).unwrap();
    let game = storage_db::list_games(&db, &Default::default())
        .unwrap()
        .remove(0);
    (db, GameDataTarget::from_game(&game))
}
fn assert_selected(root: &Path, b: &OwnerBinding) {
    assert!(owner(root).unwrap().as_ref() == Some(b));
    assert!(selected(root).unwrap().as_ref() == Some(b));
    let config = cloud_config(root);
    assert_eq!(config.provider, b.provider);
    assert_eq!(config.local_folder, b.uri.as_deref().unwrap_or_default());
}

#[test]
fn drive_compatibility_in_both_directions() {
    let _guard = lock_account_mutation();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("cloud")).unwrap();
    fs::write(
        owner_path(root),
        br#"{"id":"a","email":"test@example.invalid"}"#,
    )
    .unwrap();
    assert_eq!(
        owner_key(root).unwrap(),
        Some(account_key("google_drive", "a"))
    );
    #[derive(Deserialize)]
    struct AccountBinding {
        id: String,
        email: String,
    }
    store_binding(&owner_path(root), &drive()).unwrap();
    let old: AccountBinding = serde_json::from_slice(&fs::read(owner_path(root)).unwrap()).unwrap();
    assert_eq!(old.id, drive().id);
    assert_eq!(old.email, drive().label);
}

#[test]
fn first_setup_requires_idle_session_then_adopts_and_reselects() {
    let _guard = lock_account_mutation();
    let cloud = crate::cloud_sync_state::CloudSyncState::default();
    let change = AccountChangeGuard::begin(&cloud);
    assert!(cloud.account_changing.load(Ordering::SeqCst));
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (db, target) = game(system_catalog::LYNX.id);
    let saves = target.saves_dir(root).unwrap();
    let local = mobile_save_dir(saves.clone(), &target.system, "local");
    fs::create_dir_all(&local).unwrap();
    fs::write(local.join("save.srm"), b"local").unwrap();
    let assigned = mobile_save_dir(saves, &target.system, &drive().key());
    assert!(adopt(root, &db, true, drive()).is_err());
    assert!(!assigned.exists() && owner(root).unwrap().is_none());
    assert_eq!(
        adopt(root, &db, false, drive()).unwrap(),
        Adoption::Selected
    );
    assert_eq!(fs::read(assigned.join("save.srm")).unwrap(), b"local");
    let original = fs::read(owner_path(root)).unwrap();
    clear_selected(root).unwrap();
    assert!(selected(root).unwrap().is_none());
    let mut renamed = drive();
    renamed.label = "updated".into();
    assert_eq!(
        adopt(root, &db, true, renamed.clone()).unwrap(),
        Adoption::Selected
    );
    assert!(selected(root).unwrap() == Some(renamed));
    assert_eq!(fs::read(owner_path(root)).unwrap(), original);
    drop(change);
    assert!(!cloud.account_changing.load(Ordering::SeqCst));
}

#[test]
fn switches_snapshot_previous_only_after_confirmation() {
    let _guard = lock_account_mutation();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (db, target) = game(system_catalog::NES.id);
    let unit = game_sync_units(root, &target).unwrap().remove(0);
    fs::create_dir_all(unit.local_dir()).unwrap();
    let mut previous = drive();
    adopt(root, &db, false, previous.clone()).unwrap();
    for next in [folder("a"), folder("b"), drive()] {
        fs::write(unit.local_dir().join("save.srm"), previous.key()).unwrap();
        assert_eq!(
            adopt(root, &db, false, next.clone()).unwrap(),
            Adoption::NeedsConfirmation
        );
        assert_selected(root, &previous);
        assert!(saves::read_switch(root).unwrap().is_none());
        assert!(!saves::has_snapshot(root, &previous.key(), &unit));
        assert!(confirm_switch(root, &db).unwrap() == next);
        assert!(pending().is_none());
        assert_selected(root, &next);
        assert!(saves::has_snapshot(root, &previous.key(), &unit));
        assert!(saves::restore(root, &previous.key(), &unit).unwrap());
        assert_eq!(
            fs::read_to_string(unit.local_dir().join("save.srm")).unwrap(),
            previous.key()
        );
        previous = next;
    }
}

#[test]
fn recover_interrupted_switch_and_resave_block() {
    let _guard = lock_account_mutation();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (db, target) = game(system_catalog::NES.id);
    let unit = game_sync_units(root, &target).unwrap().remove(0);
    let next = folder("new");
    adopt(root, &db, false, drive()).unwrap();
    adopt(root, &db, false, next.clone()).unwrap();
    let journal = root.join("android-checkpoints").join(unit.key());
    fs::create_dir_all(&journal).unwrap();
    fs::write(journal.join("needs-resave"), b"1").unwrap();
    assert!(confirm_switch(root, &db).is_err());
    assert!(!saves::read_switch(root).unwrap().unwrap().prepared);
    assert_eq!(owner_key(root).unwrap(), Some(drive().key()));
    assert!(saves::read_switch(root).unwrap().is_none());
    assert_selected(root, &drive());
    saves::begin_switch(root, &drive().key(), &next.key()).unwrap();
    saves::mark_prepared(root).unwrap();
    store_binding(&owner_path(root), &next).unwrap();
    assert!(confirm_switch(root, &db).unwrap() == next);
    assert!(!saves::has_snapshot(root, &next.key(), &unit));
    assert_eq!(owner_key(root).unwrap(), Some(next.key()));
    assert_selected(root, &next);
    assert!(saves::read_switch(root).unwrap().is_none());
}

/// PSP saves through the first sign-in, a change of the account and a sign-out.
#[test]
fn memory_sticks_stay_with_their_account() {
    let _guard = lock_account_mutation();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (db, target) = game(system_catalog::PSP.id);
    let saves = target.saves_dir(root).unwrap();
    let stick = |account: &str| mobile_save_dir(saves.clone(), &target.system, account);
    let file = |account: &str| stick(account).join("PSP/SAVEDATA/ULUS1/DATA.BIN");
    let write = |account: &str, text: &str| {
        fs::create_dir_all(file(account).parent().unwrap()).unwrap();
        fs::write(file(account), text).unwrap();
    };
    let read = |account: &str| fs::read_to_string(file(account)).ok();
    write("local", "local");
    let interrupted = stick("local").join("complete.nostyra.tmp");
    fs::write(&interrupted, "").unwrap();
    let refused = adopt(root, &db, false, drive()).unwrap_err().to_string();
    assert!(
        refused.contains("Game: Saving was interrupted"),
        "{refused}"
    );
    assert!(owner(root).unwrap().is_none());
    fs::remove_file(&interrupted).unwrap();

    let (first, second) = (drive(), folder("b"));
    adopt(root, &db, false, first.clone()).unwrap();
    assert_eq!(read(&first.key()).as_deref(), Some("local"));
    write(&first.key(), "of the first");
    adopt(root, &db, false, second.clone()).unwrap();
    confirm_switch(root, &db).unwrap();
    assert_eq!(read(&second.key()), None, "nothing of the first account");
    write(&second.key(), "of the second");
    clear_selected(root).unwrap();
    adopt(root, &db, false, first.clone()).unwrap();
    confirm_switch(root, &db).unwrap();
    assert_eq!(read(&first.key()).as_deref(), Some("of the first"));
    assert_eq!(read(&second.key()).as_deref(), Some("of the second"));
    assert_eq!(read("local").as_deref(), Some("local"));
}
