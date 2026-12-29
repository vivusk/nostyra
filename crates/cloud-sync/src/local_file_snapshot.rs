//! What a unit's local folder holds right now: a recursive walk with relative `/`
//! paths, filtered by the scope's path rules. A file's sha256 is computed only when
//! its size or mtime differ from the base stat (otherwise the base sha is reused);
//! files over the size cap are never hashed (`sync_scope_maps` decides about them).

use std::collections::BTreeMap;
use std::path::Path;
use std::time::UNIX_EPOCH;

use ipc_protocol::may_hold_stick_saves;

use crate::base_manifest_store::{BaseManifest, LocalStat};
use crate::cloud_sync_error::CloudSyncError;
use crate::content_hash::sha256_file;
use crate::disk;
use crate::sync_scope::{is_excluded_dir, SyncScope};
use crate::sync_staging::is_safe_relative_path;

/// One local file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFile {
    pub stat: LocalStat,
    /// Hex sha256; `None` for a file over the size cap (not hashed).
    pub sha256: Option<String>,
}

/// The unit folder's files by relative path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalSnapshot {
    pub files: BTreeMap<String, LocalFile>,
    /// How many files were hashed (the rest reused the base sha); for tests / logs.
    pub hashed: usize,
}

/// Whether every in-scope cloud file still has its recorded local copy.
/// Missing files (including when states were previously disabled) need planning.
pub(crate) fn cloud_files_match_base(dir: &Path, base: &BaseManifest, scope: &SyncScope) -> bool {
    base.manifest.files.iter().all(|(path, entry)| {
        if entry.deleted_at.is_some() || !scope.in_scope(path, entry.size) {
            return true;
        }
        let Some(recorded) = base.local.get(path).filter(|stat| stat.modified_ms != 0) else {
            return false;
        };
        if !is_safe_relative_path(path) {
            return false;
        }
        let relative = Path::new(path);
        let parents_are_dirs = relative.ancestors().skip(1).all(|parent| {
            parent.as_os_str().is_empty()
                || disk::symlink_metadata(dir.join(parent)).is_ok_and(|meta| meta.is_dir())
        });
        parents_are_dirs
            && disk::symlink_metadata(dir.join(relative))
                .is_ok_and(|meta| meta.is_file() && stat_of(&meta) == *recorded)
    })
}

/// Walks `dir` (absent folder = empty snapshot). Symlinks and non-UTF-8 names are
/// skipped (logged). The Android scope only examines files at the root and in the folders
/// of a memory stick that hold saves.
pub fn snapshot_local_dir(
    dir: &Path,
    base: Option<&BaseManifest>,
    scope: &SyncScope,
) -> Result<LocalSnapshot, CloudSyncError> {
    let mut snapshot = LocalSnapshot::default();
    if !disk::is_dir(dir) {
        return Ok(snapshot);
    }
    let mut folders = vec![(dir.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = folders.pop() {
        let entries = disk::read_dir(&folder).map_err(|err| CloudSyncError::io(&folder, err))?;
        for entry in entries {
            let entry = entry.map_err(|err| CloudSyncError::io(&folder, err))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|err| CloudSyncError::io(&path, err))?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                tracing::warn!(target: "cloud_sync", "skipping non-UTF-8 path {}", path.display());
                continue;
            };
            let rel = format!("{prefix}{name}");
            if kind.is_dir() {
                let is_walked = match scope.android {
                    true => may_hold_stick_saves(&rel),
                    false => !is_excluded_dir(&rel),
                };
                if is_walked {
                    folders.push((path, format!("{rel}/")));
                }
                continue;
            }
            // A symbolic link is neither.
            if !kind.is_file() || scope.excluded_path(&rel) {
                continue;
            }
            let meta = entry
                .metadata()
                .map_err(|err| CloudSyncError::io(&path, err))?;
            let stat = stat_of(&meta);
            let sha256 = if scope.over_cap(stat.size) {
                None
            } else if let Some(sha) = reusable_sha(base, &rel, stat) {
                Some(sha)
            } else {
                snapshot.hashed += 1;
                Some(sha256_file(&path).map_err(|err| CloudSyncError::io(&path, err))?)
            };
            snapshot.files.insert(rel, LocalFile { stat, sha256 });
        }
    }
    Ok(snapshot)
}

/// Size + mtime (unix ms; 0 when the OS gives none) of a file.
pub(crate) fn stat_of(meta: &disk::Metadata) -> LocalStat {
    LocalStat {
        size: meta.len(),
        modified_ms: meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |age| u64::try_from(age.as_millis()).unwrap_or(u64::MAX)),
    }
}

/// The base sha when the base recorded the same size + mtime (mtime 0 = unknown,
/// never trusted).
fn reusable_sha(base: Option<&BaseManifest>, rel: &str, stat: LocalStat) -> Option<String> {
    let base = base?;
    let recorded = base.local.get(rel)?;
    (*recorded == stat && stat.modified_ms != 0).then(|| base.live_sha(rel).map(str::to_string))?
}

#[cfg(test)]
#[path = "local_file_snapshot_tests.rs"]
mod tests;
