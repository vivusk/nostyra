//! Host-side SAF contract tests backed by real files.
use crate::{metadata_read_cap::metadata_too_large, CloudError, DocumentTree, ListEntry};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

/// Single-call fault injected into the next matching operation.
#[derive(Clone, Copy)]
pub enum Fault {
    /// Fail after writing N bytes.
    Cut(u64),
    /// Document unavailable when reopening for import.
    MissingOnImport,
    /// Simulate a provider opening for overwrite but ignoring truncate.
    IgnoreTruncate,
    /// No folder access.
    Denied,
    /// No space available.
    Full,
    /// Slow request.
    Delay(Duration),
}
/// Plain directory implementing the document bridge contract.
pub struct FsDocumentTree {
    root: PathBuf,
    fault: Mutex<Option<Fault>>,
}
fn error(e: io::Error) -> CloudError {
    match e.kind() {
        io::ErrorKind::NotFound => CloudError::NotFound,
        io::ErrorKind::PermissionDenied => CloudError::AuthExpired,
        _ => super::document_folder_scratch::local(e),
    }
}
impl FsDocumentTree {
    /// Start with no faults.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            fault: Mutex::default(),
        }
    }
    /// Arm one fault.
    pub fn inject(&self, fault: Fault) {
        *self.fault.lock().unwrap_or_else(|e| e.into_inner()) = Some(fault);
    }
    fn begin(
        &self,
        path: &str,
        deadline: Option<Instant>,
        writing: bool,
    ) -> Result<(PathBuf, Option<Fault>), CloudError> {
        if !crate::is_safe_relative_path(path) {
            return Err(CloudError::Other("invalid path".into()));
        }
        let fault = self
            .fault
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take_if(|f| writing || matches!(f, Fault::Denied | Fault::Delay(_)));
        match fault {
            Some(Fault::Denied) => return Err(CloudError::AuthExpired),
            Some(Fault::Full) => return Err(CloudError::QuotaFull),
            Some(Fault::Delay(d)) => std::thread::sleep(deadline.map_or(d, |end| {
                d.min(end.saturating_duration_since(Instant::now()))
            })),
            _ => {}
        }
        crate::content_hash::check_deadline(deadline).map_err(error)?;
        Ok((self.root.join(path), fault))
    }
}
impl DocumentTree for FsDocumentTree {
    fn label(&self) -> String {
        self.root.display().to_string()
    }
    fn list(&self, path: &str, d: Option<Instant>) -> Result<Vec<ListEntry>, CloudError> {
        fs::read_dir(self.begin(path, d, false)?.0)
            .map_err(error)?
            .map(|entry| {
                let entry = entry.map_err(error)?;
                Ok(ListEntry {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    is_dir: entry.file_type().map_err(error)?.is_dir(),
                })
            })
            .collect()
    }
    fn export(
        &self,
        path: &str,
        dest: &Path,
        limit: Option<u64>,
        d: Option<Instant>,
    ) -> Result<u64, CloudError> {
        let source = fs::File::open(self.begin(path, d, false)?.0).map_err(error)?;
        let mut out = fs::File::create(dest).map_err(super::document_folder_scratch::local)?;
        let size = io::copy(
            &mut source.take(limit.map_or(u64::MAX, |v| v.saturating_add(1))),
            &mut out,
        )
        .map_err(error)?;
        if limit.is_some_and(|max| size > max) {
            return Err(metadata_too_large(path));
        }
        Ok(size)
    }
    fn import(&self, path: &str, source: &Path, d: Option<Instant>) -> Result<u64, CloudError> {
        let (target, fault) = self.begin(path, d, true)?;
        if matches!(fault, Some(Fault::MissingOnImport)) {
            return Err(CloudError::NotFound);
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(error)?;
        }
        let mut input = fs::File::open(source).map_err(error)?;
        let mut out = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(!matches!(fault, Some(Fault::IgnoreTruncate)))
            .open(&target)
            .map_err(error)?;
        if let Some(Fault::Cut(n)) = fault {
            io::copy(&mut input.take(n), &mut out).map_err(error)?;
            return Err(CloudError::Other("interrupted".into()));
        }
        io::copy(&mut input, &mut out).map_err(error)?;
        drop(out);
        Ok(fs::metadata(target).map_err(error)?.len())
    }
    fn delete(&self, path: &str, recursive: bool, d: Option<Instant>) -> Result<(), CloudError> {
        let (target, _) = self.begin(path, d, true)?;
        let result = if recursive {
            fs::remove_dir_all(target)
        } else {
            fs::remove_file(target)
        };
        match result {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(error(e)),
            _ => Ok(()),
        }
    }
}
