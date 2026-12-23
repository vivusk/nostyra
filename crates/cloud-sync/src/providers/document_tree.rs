use crate::{CloudError, ListEntry};
use std::{path::Path, time::Instant};
/// Folder access via a document provider. Map denied, full and timeout to AuthExpired, QuotaFull and Offline.
pub trait DocumentTree: Send + Sync {
    /// Children of `path` (relative to the picked folder, `/`-separated).
    fn list(&self, path: &str, deadline: Option<Instant>) -> Result<Vec<ListEntry>, CloudError>;
    /// Copies the document into the private file `dest`; `Other` when over `limit`.
    fn export(
        &self,
        path: &str,
        dest: &Path,
        limit: Option<u64>,
        deadline: Option<Instant>,
    ) -> Result<u64, CloudError>;
    /// Creates parents, then creates or truncates `path` with the bytes of `source`;
    /// returns the stored size re-queried after closing the document.
    fn import(
        &self,
        path: &str,
        source: &Path,
        deadline: Option<Instant>,
    ) -> Result<u64, CloudError>;
    /// Deletes a file or (recursive) folder; already gone = ok.
    fn delete(
        &self,
        path: &str,
        recursive: bool,
        deadline: Option<Instant>,
    ) -> Result<(), CloudError>;
    /// Display label of the selected folder.
    fn label(&self) -> String;
}
