use crate::{content_hash::to_hex, CloudError};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) fn local(err: io::Error) -> CloudError {
    match err.kind() {
        io::ErrorKind::TimedOut => CloudError::Offline,
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => CloudError::QuotaFull,
        // A missing scratch file must never look like a missing remote manifest.
        _ => CloudError::Other(err.to_string()),
    }
}

pub(super) struct ScratchDir {
    path: PathBuf,
    next: AtomicU64,
}
impl ScratchDir {
    pub fn new(root: &Path) -> Result<Self, CloudError> {
        let mut id = [0; 8];
        getrandom::fill(&mut id).map_err(|e| CloudError::Other(e.to_string()))?;
        let path = root.join(to_hex(&id));
        fs::create_dir_all(root).map_err(local)?;
        fs::create_dir(&path).map_err(local)?;
        Ok(Self {
            path,
            next: AtomicU64::new(0),
        })
    }
    pub fn file(&self) -> Result<ScratchFile, CloudError> {
        fs::create_dir_all(&self.path).map_err(local)?;
        Ok(ScratchFile(self.path.join(
            self.next.fetch_add(1, Ordering::Relaxed).to_string(),
        )))
    }
}
impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
pub(super) struct ScratchFile(pub PathBuf);
impl Drop for ScratchFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
