//! Which local files of a [`crate::ConflictRule::NewerWins`] unit came from the cloud and
//! were not touched since: `<data>/cloud/received/<unit key>.json`.
//!
//! A pulled file carries the time of its download, which says nothing about when the user
//! made the change. The base tells the two apart, but there is none (or one from before)
//! after a switch to another account or when it was lost; this record depends on neither.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::base_manifest_store::LocalStat;
use crate::cloud_sync_error::CloudSyncError;
use crate::disk;
use crate::local_file_snapshot::LocalFile;
use crate::sync_manifest::RemoteManifest;

/// The received files of one unit by relative path. Empty for units that ask the user.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ReceivedFiles {
    files: BTreeMap<String, ReceivedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ReceivedFile {
    sha256: String,
    /// The file as it was put in place: any later write changes the time.
    stat: LocalStat,
    /// Unix seconds of the change on the device that made it.
    changed_at: u64,
}

impl ReceivedFiles {
    /// The record of `unit_key`; none or a damaged one (logged) = nothing received.
    pub(crate) fn load(data_root: &Path, unit_key: &str) -> Result<Self, CloudSyncError> {
        let path = record_path(data_root, unit_key);
        let bytes = match disk::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(CloudSyncError::io(path, err)),
        };
        Ok(serde_json::from_slice(&bytes).unwrap_or_else(|err| {
            tracing::warn!(target: "cloud_sync", "ignoring damaged {}: {err}", path.display());
            Self::default()
        }))
    }

    /// Adds the files just `pulled` from `manifest` and saves the record.
    pub(crate) fn record(
        &mut self,
        data_root: &Path,
        unit_key: &str,
        manifest: &RemoteManifest,
        pulled: &BTreeMap<String, LocalStat>,
    ) -> Result<(), CloudSyncError> {
        for (path, stat) in pulled {
            if let Some(entry) = manifest.files.get(path) {
                let received = ReceivedFile {
                    sha256: entry.sha256.clone(),
                    stat: *stat,
                    changed_at: entry.modified_at,
                };
                self.files.insert(path.clone(), received);
            }
        }
        let path = record_path(data_root, unit_key);
        let bytes = serde_json::to_vec_pretty(self).map_err(|source| CloudSyncError::Json {
            what: "received files",
            source,
        })?;
        if let Some(parent) = path.parent() {
            disk::create_dir_all(parent).map_err(|err| CloudSyncError::io(parent, err))?;
        }
        disk::write_atomically(&path, &bytes).map_err(|err| CloudSyncError::io(&path, err))
    }

    /// When the content of `file` was changed on the device it came from; `None` when it was
    /// written on this device.
    pub(crate) fn changed_at(&self, path: &str, file: &LocalFile) -> Option<u64> {
        let received = self.files.get(path)?;
        let untouched =
            received.stat == file.stat && file.sha256.as_deref() == Some(&received.sha256);
        untouched.then_some(received.changed_at)
    }
}

/// `<data>/cloud/received/<unit key>.json`.
fn record_path(data_root: &Path, unit_key: &str) -> PathBuf {
    let dir = data_root.join("cloud").join("received");
    dir.join(format!("{unit_key}.json"))
}
