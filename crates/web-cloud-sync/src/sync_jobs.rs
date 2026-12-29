//! One request after the other; the outcomes are put as the desktop app puts them
//! (`cloud_game_result.rs`, `cloud_change_detection.rs` there).

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use cloud_sync::providers::local_folder_provider::LocalFolderProvider;
use cloud_sync::{
    account_key, read_index, scope_maps, snapshot_local_dir, sync_unit, BaseManifestStore, Choice,
    CloudError, CloudStorageProvider, Conflict, ConflictRule, DeviceIdentity, RemoteManifest,
    SyncContext, SyncOptions, SyncOutcome, SyncProgress, SyncScope, SyncStatus, SyncUnit,
    SyncUnitError, MANIFEST_FILE,
};
use web_disk::fs;

use crate::requests::{Answer, ConflictAnswer, Request, Session, UnitRef};

/// Where the page has put the folders.
pub struct Roots {
    pub data: PathBuf,
    /// The folder the user chose to sync with.
    pub folder: PathBuf,
}

/// Does what `request` says. `progress` stops it from outside.
pub fn answer(roots: &Roots, request: Request, progress: &SyncProgress) -> Answer {
    let provider = LocalFolderProvider::new(&roots.folder);
    let result = match request {
        Request::Check => check(&roots.folder),
        Request::Changed { session, units } => changed(roots, &provider, &session, &units),
        Request::Pending { session, unit } => {
            let pending = unit_of(roots, &unit).is_some_and(|unit| {
                let base = bases(roots, &session).load(&unit).ok().flatten();
                is_dirty(&unit, base.as_ref(), &scope(&session, &unit))
            });
            Ok(Answer::Pending { pending })
        }
        Request::Sync {
            session,
            unit,
            before_play,
            choice,
        } => {
            let options = match before_play {
                true => SyncOptions::pull_only(),
                false => SyncOptions::both(),
            };
            let options = match choice {
                Some(ConflictAnswer::KeepLocal) => options.with_choice(Choice::KeepLocal),
                Some(ConflictAnswer::UseRemote) => options.with_choice(Choice::UseRemote),
                None => options,
            };
            sync(roots, &provider, &session, &unit, options, progress)
        }
    };
    result.unwrap_or_else(|error| failed(&error))
}

fn check(folder: &Path) -> Result<Answer, SyncUnitError> {
    if !fs::is_dir(folder) {
        return Ok(skipped("Nostyra cannot reach the folder."));
    }
    let probe = folder.join(".nostyra-write-test-web");
    let is_writable = fs::write(&probe, b"x").is_ok();
    let _ = fs::remove_file(&probe);
    Ok(match is_writable {
        true => Answer::Ready,
        false => skipped("Nostyra cannot write to this folder."),
    })
}

fn skipped(reason: &str) -> Answer {
    Answer::Skipped {
        reason: reason.to_owned(),
    }
}

fn unit_of(roots: &Roots, unit: &UnitRef) -> Option<SyncUnit> {
    match unit {
        UnitRef::CoreChoices => Some(SyncUnit::core_choices(&roots.data)),
        UnitRef::Game { system, sha1, dir } => {
            if !cloud_sync::is_safe_relative_path(dir) {
                return None;
            }
            SyncUnit::game(system, sha1, roots.data.join(dir))
        }
    }
}

/// Like a phone, the browser takes the in-game saves and what our cores have saved; other
/// states are of cores it does not have. Those of its own other player come on top.
fn scope(session: &Session, unit: &SyncUnit) -> SyncScope {
    if unit.is_core_choices() {
        return SyncScope {
            only_small_json: true,
            ..SyncScope::default()
        };
    }
    SyncScope {
        android: true,
        sync_states: false,
        own_core_states: session.sync_states,
        web_files: session.sync_states,
        ..SyncScope::default()
    }
}

fn bases(roots: &Roots, session: &Session) -> BaseManifestStore {
    BaseManifestStore::new(&roots.data, &account_key("web", &session.account_id))
}

fn changed(
    roots: &Roots,
    provider: &dyn CloudStorageProvider,
    session: &Session,
    units: &[UnitRef],
) -> Result<Answer, SyncUnitError> {
    let (index, _) = read_index(provider)?;
    let bases = bases(roots, session);
    let has_work = |unit: &UnitRef| {
        let Some(unit) = unit_of(roots, unit) else {
            return false;
        };
        let base = bases.load(&unit).ok().flatten();
        let generation = base.as_ref().map(|base| base.manifest.generation);
        let entry = index.units.get(&unit.key());
        entry.is_some_and(|entry| entry.needs_sync(generation))
            || is_dirty(&unit, base.as_ref(), &scope(session, &unit))
    };
    let units = units.iter().enumerate();
    Ok(Answer::Changed {
        units: units
            .filter(|(_, unit)| has_work(unit))
            .map(|(place, _)| place)
            .collect(),
    })
}

fn is_dirty(unit: &SyncUnit, base: Option<&cloud_sync::BaseManifest>, scope: &SyncScope) -> bool {
    let Ok(snapshot) = snapshot_local_dir(unit.local_dir(), base, scope) else {
        return true; // the sync itself will say what is wrong
    };
    let maps = scope_maps(&snapshot, base, None, scope);
    match base {
        Some(_) => maps.local != maps.base,
        None => !maps.local.is_empty(),
    }
}

fn sync(
    roots: &Roots,
    provider: &dyn CloudStorageProvider,
    session: &Session,
    unit: &UnitRef,
    options: SyncOptions,
    progress: &SyncProgress,
) -> Result<Answer, SyncUnitError> {
    let Some(unit) = unit_of(roots, unit) else {
        return Ok(skipped("no save folder"));
    };
    let device = DeviceIdentity::load_or_create_named(&roots.data, &session.device_name)
        .map_err(|error| CloudError::Other(format!("device identity: {error}")))?;
    let options = match unit.is_core_choices() {
        true => options.with_conflict_rule(ConflictRule::NewerWins),
        false => options,
    };
    let context = SyncContext {
        provider,
        data_root: &roots.data,
        bases: &bases(roots, session),
        device: &device,
        scope: scope(session, &unit),
        progress,
    };
    let outcome = sync_unit(&context, &unit, options)?;
    Ok(answer_of(provider, &unit, &outcome))
}

fn answer_of(
    provider: &dyn CloudStorageProvider,
    unit: &SyncUnit,
    outcome: &SyncOutcome,
) -> Answer {
    match &outcome.status {
        SyncStatus::NeedsChoice => conflict(provider, unit, &outcome.conflicts),
        SyncStatus::Busy => Answer::Offline,
        SyncStatus::RemotePending { .. } => {
            skipped("waiting for your sync app to finish copying this save")
        }
        SyncStatus::RemoteInconsistent { .. } => {
            skipped("cloud copy damaged; kept this browser's saves")
        }
        SyncStatus::PushAborted { .. } => skipped("a save changed during sync"),
        SyncStatus::Synced if !outcome.skipped_busy.is_empty() => skipped("in use"),
        SyncStatus::Synced => Answer::Synced {
            changed_here: !outcome.pulled.is_empty() || !outcome.deleted_local.is_empty(),
        },
    }
}

fn conflict(
    provider: &dyn CloudStorageProvider,
    unit: &SyncUnit,
    conflicts: &[Conflict],
) -> Answer {
    let modified = |conflict: &Conflict| {
        let meta = fs::metadata(unit.local_dir().join(&conflict.path)).ok()?;
        let age = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        i64::try_from(age.as_secs()).ok()
    };
    let manifest = provider.read(&format!("{}{MANIFEST_FILE}", unit.remote_prefix()));
    let manifest = manifest
        .ok()
        .and_then(|(bytes, _)| RemoteManifest::parse(&bytes).ok());
    Answer::Conflict {
        files: conflicts.iter().map(|one| one.path.clone()).collect(),
        local_time: conflicts.iter().filter_map(modified).max(),
        remote_time: manifest
            .as_ref()
            .and_then(|manifest| i64::try_from(manifest.updated_at).ok()),
        remote_device: manifest.map(|manifest| manifest.device_name),
    }
}

fn failed(error: &SyncUnitError) -> Answer {
    match error {
        SyncUnitError::Cancelled => Answer::Offline,
        SyncUnitError::Cloud(error) if error.is_transient() => Answer::Offline,
        SyncUnitError::Cloud(CloudError::AuthExpired) => Answer::SignIn,
        other => {
            tracing::warn!(target: "cloud_sync", "{other}");
            skipped(&other.to_string())
        }
    }
}
