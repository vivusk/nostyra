//! The storage a sync account offers: path-based operations on one remote root
//! (`nostyra-cloud/v1/` inside the app folder). Paths are relative, `/`-separated,
//! never `..`. Providers stay ~5 calls each; all sync rules live in the executor.

use std::io::{Read, Write};
use std::sync::Arc;

use crate::cloud_error::CloudError;
use crate::http_transport::RequestBudget;

/// Opaque provider revision of a file (etag / rev / our own sha).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Rev(pub String);

/// One child of a listed remote folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEntry {
    /// Plain name (no `/`).
    pub name: String,
    pub is_dir: bool,
}

/// One sync account's remote storage.
pub trait CloudStorageProvider: Send + Sync {
    /// Emit optional account I/O totals at the end of a job.
    fn log_job(&self, _elapsed: std::time::Duration) {}

    /// External clients may deliver a manifest before its blobs.
    fn late_blob_policy(&self) -> Option<crate::LateBlobPolicy> {
        None
    }

    /// Children of `dir` (`""` = root). A missing folder is `NotFound`.
    fn list(&self, dir: &str) -> Result<Vec<ListEntry>, CloudError>;

    /// The whole file and its revision (small files: manifests, `index.json`). A
    /// file over [`crate::metadata_read_cap::MAX_METADATA_BYTES`] is `Other`
    /// (treated as corrupt, never buffered whole).
    fn read(&self, path: &str) -> Result<(Vec<u8>, Rev), CloudError>;

    /// Returns metadata content when the file's revision differs.
    /// `Ok(None)` means its revision still matches; a missing file is `NotFound`.
    fn read_if_changed(
        &self,
        path: &str,
        known: Option<&Rev>,
    ) -> Result<Option<(Vec<u8>, Rev)>, CloudError> {
        let current = self.read(path)?;
        Ok((known != Some(&current.1)).then_some(current))
    }

    /// Streams the file into `out` chunk by chunk (blobs: never held in memory) and
    /// returns its revision. A writer error (e.g. the sync was cancelled) aborts the
    /// download.
    fn read_to(&self, path: &str, out: &mut dyn Write) -> Result<Rev, CloudError>;

    /// Creates / replaces `path`. `expect = Some(rev)`: only when the file still has
    /// that revision (else `RevMismatch`; where the API has no conditional writes the
    /// provider re-checks the revision just before writing). `None`: no precondition.
    fn write(&self, path: &str, bytes: &[u8], expect: Option<&Rev>) -> Result<Rev, CloudError>;

    /// Streams `len` bytes from `reader` into `path` (chunked upload for big files;
    /// no precondition: blobs are written once at a fresh path). A reader error
    /// (e.g. the sync was cancelled) aborts the upload.
    fn write_large(&self, path: &str, reader: &mut dyn Read, len: u64) -> Result<Rev, CloudError>;

    /// Deletes one file; already gone = ok.
    fn delete(&self, path: &str) -> Result<(), CloudError>;

    /// Deletes a folder and everything below it; already gone = ok.
    fn delete_dir(&self, dir: &str) -> Result<(), CloudError>;

    /// Number of manifest generations between scans for unreferenced blobs.
    fn blob_gc_interval(&self) -> std::num::NonZeroU64 {
        std::num::NonZeroU64::MIN
    }

    /// Human-readable account name for Settings ("user@example.com", folder path).
    fn account_label(&self) -> String;

    /// The same account with every request (token refresh included) held to
    /// `budget`, e.g. the pre-play deadline: a view sharing sign-in and caches.
    /// `None` = no budget support: use `self` as is.
    fn budgeted(&self, _budget: RequestBudget) -> Option<Arc<dyn CloudStorageProvider>> {
        None
    }
}

/// Reads `path`, mapping `NotFound` to `None`.
pub fn read_optional(
    provider: &dyn CloudStorageProvider,
    path: &str,
) -> Result<Option<(Vec<u8>, Rev)>, CloudError> {
    match provider.read(path) {
        Ok(found) => Ok(Some(found)),
        Err(CloudError::NotFound) => Ok(None),
        Err(err) => Err(err),
    }
}
