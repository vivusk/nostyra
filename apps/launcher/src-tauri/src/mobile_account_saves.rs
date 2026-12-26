//! Account-local snapshots preserve pending saves in the shared folder while accounts change.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use cloud_sync::SyncUnit;
use serde::{Deserialize, Serialize};

#[cfg(any(mobile, test))]
use crate::cloud_unit_guard::mobile_save_dir;
use crate::cloud_unit_guard::uses_android_account_save_dir;
use crate::mobile_save_checkpoint::sync_dir;
use crate::mobile_save_pair::SavePair;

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
        sync_dir(parent)?;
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
    super::mobile_save_checkpoint::recover(unit.local_dir(), &journal)?;
    if super::mobile_save_checkpoint::needs_resave(&journal) {
        return Err(io::Error::other(
            "Save was interrupted. Play and save again before switching accounts.",
        ));
    }
    let pair = SavePair::capture(unit.local_dir())?;
    let path = switch_dir(root).join(format!("{}.json", unit.key()));
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("invalid snapshot path"))?;
    fs::create_dir_all(parent)?;
    sync_dir(&switch_dir(root))?;
    sync_dir(&root.join("cloud"))?;
    config_layers::write_atomically(&path, &serde_json::to_vec(&pair).map_err(io::Error::other)?)?;
    sync_parent(&path)
}

/// Stage each shared-folder sync unit, including games hidden by folder removal.
pub fn stage_library(root: &Path, account: &str, db: &storage_db::Connection) -> io::Result<()> {
    let games = storage_db::list_games_including_detached(db).map_err(io::Error::other)?;
    let mut seen = std::collections::BTreeSet::new();
    for game in games {
        if !crate::mobile_platform_catalog::plays_on_mobile(&game.platform_id)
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

/// First sync setup adopts saves made before the phone had a cloud save owner.
#[cfg(any(mobile, test))]
pub fn adopt_local_saves(
    root: &Path,
    account: &str,
    db: &storage_db::Connection,
) -> io::Result<()> {
    let games = storage_db::list_games_including_detached(db).map_err(io::Error::other)?;
    let mut saves = Vec::new();
    for game in games {
        if !uses_android_account_save_dir(&game.platform_id) {
            continue;
        }
        let mut target = crate::commands::game_data_target::GameDataTarget::from_game(&game);
        target.missing = false;
        if let Some(dir) = target.saves_dir(root) {
            let journal = checkpoint_dir(root, &target.system, &target.content_sha1, "local");
            let local = mobile_save_dir(dir.clone(), &target.system, "local");
            let assigned = mobile_save_dir(dir, &target.system, account);
            // All games before the first copy: the player goes on with the local saves if
            // one of them stops this, and would find the copies of today next time.
            check_local_save(&local, &journal).map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", game.title))
            })?;
            saves.push((local, assigned, journal));
        }
    }
    for (local, assigned, journal) in saves {
        adopt_local_save(&local, &assigned, &journal)?;
    }
    Ok(())
}

/// Finishes what can be finished, and refuses a save that only its game can repair.
fn check_local_save(local: &Path, journal: &Path) -> io::Result<()> {
    super::mobile_save_checkpoint::recover(local, journal)?;
    if super::mobile_save_checkpoint::needs_resave(journal) {
        return Err(io::Error::other(
            "Play and save again before enabling cloud saves.",
        ));
    }
    if cloud_sync::has_interrupted_stick_write(local) {
        return Err(io::Error::other(
            "Saving was interrupted. Start the game once before enabling cloud saves.",
        ));
    }
    Ok(())
}

pub(crate) fn adopt_local_save(local: &Path, assigned: &Path, journal: &Path) -> io::Result<()> {
    check_local_save(local, journal)?;
    let scope = cloud_sync::SyncScope {
        android: true,
        sync_states: false,
        own_core_states: true,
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
    // Several files are one save there, so they go together.
    ipc_protocol::adopt_stick_saves(local, assigned)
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
                    sync_dir(
                        dest.parent()
                            .ok_or_else(|| io::Error::other("invalid account directory"))?,
                    )?;
                    sync_dir(&root.join("cloud/account-saves"))?;
                    sync_dir(&root.join("cloud"))?;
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
    // Beside the save folder: one account's journal must not go into another's folder.
    if uses_android_account_save_dir(system) {
        dir.join(account)
    } else {
        dir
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
    super::mobile_save_checkpoint::recover(unit.local_dir(), &journal)?;
    if super::mobile_save_checkpoint::needs_resave(&journal) {
        return Err(io::Error::other(
            "Save was interrupted. Play and save again before switching accounts.",
        ));
    }
    let pair = SavePair::capture(unit.local_dir())?;
    let bytes = serde_json::to_vec(&pair).map_err(io::Error::other)?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("invalid snapshot path"))?;
    fs::create_dir_all(parent)?;
    config_layers::write_atomically(&path, &bytes)?;
    sync_dir(parent)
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
    pair.restore(unit.local_dir(), &journal_path(root, unit))?;
    fs::remove_file(&path)?;
    sync_parent(&path)?;
    Ok(true)
}

#[cfg(test)]
#[path = "mobile_account_saves_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mobile_account_saves_own_core_tests.rs"]
mod own_core_tests;
