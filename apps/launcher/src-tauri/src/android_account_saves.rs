//! Account-local snapshots preserve pending saves in the shared folder while accounts change.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use cloud_sync::SyncUnit;
use serde::{Deserialize, Serialize};

#[cfg(target_os = "android")]
use crate::cloud_unit_guard::android_save_dir;
use crate::cloud_unit_guard::uses_android_account_save_dir;

#[derive(Serialize, Deserialize)]
struct SavePair {
    sram: Option<Vec<u8>>,
    rtc: Option<Vec<u8>>,
}

#[derive(Serialize, Deserialize)]
pub struct SwitchJournal {
    pub previous: String,
    pub next: String,
    pub prepared: bool,
}

fn switch_dir(root: &Path) -> PathBuf {
    root.join("cloud/account-switch")
}
fn switch_file(root: &Path) -> PathBuf {
    root.join("cloud/account-switch.json")
}

pub fn read_switch(root: &Path) -> io::Result<Option<SwitchJournal>> {
    match fs::read(switch_file(root)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(io::Error::other),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn sync_parent(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::File::open(parent)?.sync_all()?;
    }
    Ok(())
}

pub fn begin_switch(root: &Path, previous: &str, next: &str) -> io::Result<()> {
    fs::create_dir_all(root.join("cloud"))?;
    let journal = SwitchJournal {
        previous: previous.into(),
        next: next.into(),
        prepared: false,
    };
    config_layers::write_atomically(
        &switch_file(root),
        &serde_json::to_vec(&journal).map_err(io::Error::other)?,
    )?;
    sync_parent(&switch_file(root))
}

pub fn stage(root: &Path, account: &str, unit: &SyncUnit) -> io::Result<()> {
    if has_snapshot(root, account, unit) {
        return Ok(());
    }
    let journal = journal_path(root, unit);
    super::android_save_checkpoint::recover(unit.local_dir(), &journal)?;
    if super::android_save_checkpoint::needs_resave(&journal) {
        return Err(io::Error::other(
            "Save was interrupted. Play and save again before switching accounts.",
        ));
    }
    let pair = SavePair {
        sram: read_optional(&unit.local_dir().join(ipc_protocol::SRAM_FILE_NAME))?,
        rtc: read_optional(&unit.local_dir().join(ipc_protocol::RTC_FILE_NAME))?,
    };
    let path = switch_dir(root).join(format!("{}.json", unit.key()));
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("invalid snapshot path"))?;
    fs::create_dir_all(parent)?;
    fs::File::open(switch_dir(root))?.sync_all()?;
    fs::File::open(root.join("cloud"))?.sync_all()?;
    config_layers::write_atomically(&path, &serde_json::to_vec(&pair).map_err(io::Error::other)?)?;
    sync_parent(&path)
}

/// Stage each shared-folder sync unit, including games hidden by folder removal.
pub fn stage_library(root: &Path, account: &str, db: &storage_db::Connection) -> io::Result<()> {
    let games = storage_db::list_games_including_detached(db).map_err(io::Error::other)?;
    let mut seen = std::collections::BTreeSet::new();
    for game in games {
        if !system_catalog::plays_on_android(&game.platform_id)
            || uses_android_account_save_dir(&game.platform_id)
        {
            continue;
        }
        let mut target = crate::commands::game_data_target::GameDataTarget::from_game(&game);
        target.missing = false;
        let units =
            crate::cloud_unit_guard::game_sync_units(root, &target).map_err(io::Error::other)?;
        for unit in units {
            if seen.insert(unit.key()) {
                stage(root, account, &unit)?;
            }
        }
    }
    Ok(())
}

/// First sign-in adopts saves made before the phone had a Drive owner.
#[cfg(target_os = "android")]
pub fn adopt_local_saves(
    root: &Path,
    account: &str,
    db: &storage_db::Connection,
) -> io::Result<()> {
    let games = storage_db::list_games_including_detached(db).map_err(io::Error::other)?;
    for game in games {
        if !uses_android_account_save_dir(&game.platform_id) {
            continue;
        }
        let mut target = crate::commands::game_data_target::GameDataTarget::from_game(&game);
        target.missing = false;
        if let Some(dir) = target.saves_dir(root) {
            let journal = checkpoint_dir(root, &target.system, &target.content_sha1, "local");
            let local = android_save_dir(dir.clone(), &target.system, "local");
            let assigned = android_save_dir(dir, &target.system, account);
            adopt_local_save(&local, &assigned, &journal)?;
        }
    }
    Ok(())
}

fn adopt_local_save(local: &Path, assigned: &Path, journal: &Path) -> io::Result<()> {
    super::android_save_checkpoint::recover(local, journal)?;
    if super::android_save_checkpoint::needs_resave(journal) {
        return Err(io::Error::other(
            "Play and save again before connecting Google Drive.",
        ));
    }
    let scope = cloud_sync::SyncScope {
        android: true,
        sync_states: false,
        ..Default::default()
    };
    let files = match fs::read_dir(local) {
        Ok(files) => files,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for file in files {
        let file = file?;
        let name = file.file_name();
        if !file.file_type()?.is_file()
            || !name.to_str().is_some_and(|name| !scope.excluded_path(name))
        {
            continue;
        }
        let destination = assigned.join(name);
        if !scope.over_cap(file.metadata()?.len()) && !destination.try_exists()? {
            fs::create_dir_all(assigned)?;
            config_layers::write_atomically(&destination, &fs::read(file.path())?)?;
        }
    }
    Ok(())
}

pub fn mark_prepared(root: &Path) -> io::Result<()> {
    let mut journal: SwitchJournal =
        serde_json::from_slice(&fs::read(switch_file(root))?).map_err(io::Error::other)?;
    journal.prepared = true;
    config_layers::write_atomically(
        &switch_file(root),
        &serde_json::to_vec(&journal).map_err(io::Error::other)?,
    )?;
    sync_parent(&switch_file(root))
}

/// Resolve an interrupted switch before reading account ownership or game saves.
pub fn recover_switch(root: &Path, owner: &str) -> io::Result<()> {
    let file = switch_file(root);
    let bytes = match fs::read(&file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let journal: SwitchJournal = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    let staged = switch_dir(root);
    if owner == journal.next && journal.prepared {
        match fs::read_dir(&staged) {
            Ok(systems) => {
                for system in systems {
                    let system = system?;
                    if !system.file_type()?.is_dir() {
                        return Err(io::Error::other("invalid staged account directory"));
                    }
                    let dest = root
                        .join("cloud/account-saves")
                        .join(&journal.previous)
                        .join(system.file_name());
                    fs::create_dir_all(&dest)?;
                    fs::File::open(
                        dest.parent()
                            .ok_or_else(|| io::Error::other("invalid account directory"))?,
                    )?
                    .sync_all()?;
                    fs::File::open(root.join("cloud/account-saves"))?.sync_all()?;
                    fs::File::open(root.join("cloud"))?.sync_all()?;
                    for entry in fs::read_dir(system.path())? {
                        let entry = entry?;
                        let target = dest.join(entry.file_name());
                        if !target.exists() {
                            fs::rename(entry.path(), &target)?;
                            sync_parent(&target)?;
                        }
                    }
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    } else if owner != journal.previous {
        return Err(io::Error::other("account switch has inconsistent owner"));
    }
    match fs::remove_dir_all(&staged) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    fs::remove_file(&file)?;
    sync_parent(&file)
}

fn snapshot_path(root: &Path, account: &str, unit: &SyncUnit) -> PathBuf {
    root.join("cloud")
        .join("account-saves")
        .join(account)
        .join(format!("{}.json", unit.key()))
}

fn journal_path(root: &Path, unit: &SyncUnit) -> PathBuf {
    root.join("android-checkpoints").join(unit.key())
}

pub fn has_snapshot(root: &Path, account: &str, unit: &SyncUnit) -> bool {
    !uses_separate_save_folder(unit) && snapshot_path(root, account, unit).exists()
}

fn uses_separate_save_folder(unit: &SyncUnit) -> bool {
    matches!(unit, SyncUnit::Game { system, .. } if uses_android_account_save_dir(system))
}

pub fn checkpoint_dir(root: &Path, system: &str, content_sha1: &str, account: &str) -> PathBuf {
    let dir = root
        .join("android-checkpoints")
        .join(system)
        .join(content_sha1);
    if system == system_catalog::PSX.id {
        dir.join(account)
    } else {
        dir
    }
}

fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Called with game and cloud jobs paused, before changing account ownership.
/// An existing snapshot belongs to an earlier switch and must never be replaced.
#[cfg(test)]
pub fn snapshot(root: &Path, account: &str, unit: &SyncUnit) -> io::Result<()> {
    let path = snapshot_path(root, account, unit);
    if path.exists() {
        return Ok(());
    }
    let journal = journal_path(root, unit);
    super::android_save_checkpoint::recover(unit.local_dir(), &journal)?;
    if super::android_save_checkpoint::needs_resave(&journal) {
        return Err(io::Error::other(
            "Save was interrupted. Play and save again before switching accounts.",
        ));
    }
    let pair = SavePair {
        sram: read_optional(&unit.local_dir().join(ipc_protocol::SRAM_FILE_NAME))?,
        rtc: read_optional(&unit.local_dir().join(ipc_protocol::RTC_FILE_NAME))?,
    };
    let bytes = serde_json::to_vec(&pair).map_err(io::Error::other)?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("invalid snapshot path"))?;
    fs::create_dir_all(parent)?;
    config_layers::write_atomically(&path, &bytes)?;
    fs::File::open(parent)?.sync_all()
}

/// Restore only while the unit is locked, before sync or loading the core.
pub fn restore(root: &Path, account: &str, unit: &SyncUnit) -> io::Result<bool> {
    if uses_separate_save_folder(unit) {
        return Ok(false);
    }
    let path = snapshot_path(root, account, unit);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let pair: SavePair = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    super::android_save_checkpoint::replace_pair(
        unit.local_dir(),
        &journal_path(root, unit),
        [pair.sram.as_deref(), pair.rtc.as_deref()],
    )?;
    fs::remove_file(&path)?;
    if let Some(parent) = path.parent() {
        fs::File::open(parent)?.sync_all()?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        super::super::android_save_checkpoint::replace_pair(
            &save,
            &journal_path(root.path(), &unit),
            [Some(b"pending-a"), None],
        )
        .unwrap();
        assert!(has_snapshot(root.path(), "account-a", &unit));
        assert!(restore(root.path(), "account-a", &unit).unwrap());
        assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"pending-a");
        assert!(!has_snapshot(root.path(), "account-a", &unit));
    }
}
