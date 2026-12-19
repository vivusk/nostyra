//! Desktop-compatible folder sync on document trees without atomic rename.
use super::{
    document_folder_scratch::{local, ScratchDir},
    document_folder_write_intent as journal,
    local_folder_provider::LOCAL_FOLDER_SUBDIR,
};
use crate::{
    content_hash::{check_deadline, copy_hashed},
    folder_client_artifacts::is_client_artifact,
    is_safe_relative_path,
    metadata_read_cap::{metadata_too_large, read_file_capped, MAX_METADATA_BYTES},
    sha256_hex, CloudError, CloudStorageProvider, DocumentTree, LateBlobPolicy, ListEntry,
    RequestBudget, Rev,
};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

/// One folder account. Budgeted views retain the same scratch directory.
#[derive(Clone)]
pub struct DocumentFolderProvider {
    tree: Arc<dyn DocumentTree>,
    scratch: Arc<ScratchDir>,
    intents: PathBuf,
    device: String,
    deadline: Option<Instant>,
}
impl DocumentFolderProvider {
    /// Pass a cache root shared by all trees and a private intent directory per account.
    pub fn new(
        tree: Arc<dyn DocumentTree>,
        scratch: &Path,
        intents: PathBuf,
        device: &str,
    ) -> Result<Self, CloudError> {
        Ok(Self {
            tree,
            scratch: Arc::new(ScratchDir::new(scratch)?),
            intents,
            device: device.to_ascii_lowercase(),
            deadline: None,
        })
    }
    fn resolve(&self, path: &str) -> Result<String, CloudError> {
        check_deadline(self.deadline).map_err(local)?;
        if !is_safe_relative_path(path) {
            return Err(CloudError::Other("unsafe remote path".into()));
        }
        if path.split('/').any(|n| is_client_artifact(n, &self.device)) {
            return Err(CloudError::NotFound);
        }
        Ok(format!("{}/{path}", LOCAL_FOLDER_SUBDIR.join("/")))
    }
    fn metadata(&self, target: &str) -> Result<Option<Vec<u8>>, CloudError> {
        let temp = self.scratch.file()?;
        match self
            .tree
            .export(target, &temp.0, Some(MAX_METADATA_BYTES), self.deadline)
        {
            Err(CloudError::NotFound) => Ok(None),
            Err(e) => Err(e),
            Ok(_) => read_file_capped(&temp.0).map(Some).map_err(local),
        }
    }
    fn import(&self, target: &str, file: &Path, len: u64) -> Result<(), CloudError> {
        check_deadline(self.deadline).map_err(local)?;
        if self.tree.import(target, file, self.deadline)? != len {
            return Err(CloudError::Other("short or untruncated write".into()));
        }
        Ok(())
    }
    fn store(&self, target: &str, bytes: &[u8]) -> Result<(), CloudError> {
        let temp = self.scratch.file()?;
        fs::write(&temp.0, bytes).map_err(local)?;
        self.import(target, &temp.0, bytes.len() as u64)
    }
    fn recover(&self, target: &str) -> Result<PathBuf, CloudError> {
        let file = self
            .intents
            .join(format!("{}.json", &sha256_hex(target.as_bytes())[..32]));
        journal::recover(
            &file,
            target,
            || self.metadata(target),
            |bytes| self.store(target, bytes),
        )?;
        Ok(file)
    }
}
impl CloudStorageProvider for DocumentFolderProvider {
    fn account_label(&self) -> String {
        self.tree.label()
    }
    fn late_blob_policy(&self) -> Option<LateBlobPolicy> {
        Some(LateBlobPolicy::FOLDER_CLIENT)
    }
    fn budgeted(&self, budget: RequestBudget) -> Option<Arc<dyn CloudStorageProvider>> {
        Some(Arc::new(Self {
            deadline: budget.deadline,
            ..self.clone()
        }))
    }
    fn list(&self, dir: &str) -> Result<Vec<ListEntry>, CloudError> {
        check_deadline(self.deadline).map_err(local)?;
        let path = if dir.is_empty() {
            LOCAL_FOLDER_SUBDIR.join("/")
        } else {
            self.resolve(dir)?
        };
        let mut entries = self.tree.list(&path, self.deadline)?;
        entries.retain(|e| {
            !e.name.contains('/')
                && is_safe_relative_path(&e.name)
                && !is_client_artifact(&e.name, &self.device)
        });
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }
    fn read(&self, path: &str) -> Result<(Vec<u8>, Rev), CloudError> {
        let target = self.resolve(path)?;
        self.recover(&target)?;
        let data = self.metadata(&target)?.ok_or(CloudError::NotFound)?;
        let rev = Rev(sha256_hex(&data));
        Ok((data, rev))
    }
    fn read_to(&self, path: &str, out: &mut dyn Write) -> Result<Rev, CloudError> {
        let target = self.resolve(path)?;
        self.recover(&target)?;
        let temp = self.scratch.file()?;
        self.tree.export(&target, &temp.0, None, self.deadline)?;
        copy_hashed(
            &mut fs::File::open(&temp.0).map_err(local)?,
            out,
            self.deadline,
        )
        .map(Rev)
        .map_err(local)
    }
    fn write(&self, path: &str, bytes: &[u8], expect: Option<&Rev>) -> Result<Rev, CloudError> {
        let target = self.resolve(path)?;
        // Small immutable blobs also arrive through write; never journal save data.
        if expect.is_none() && path.contains("/blobs/") {
            self.store(&target, bytes)?;
            return Ok(Rev(sha256_hex(bytes)));
        }
        if bytes.len() as u64 > MAX_METADATA_BYTES {
            return Err(metadata_too_large(path));
        }
        let file = self.recover(&target)?;
        let old = self.metadata(&target)?;
        if let Some(rev) = expect {
            if old.as_deref().map(sha256_hex).as_ref() != Some(&rev.0) {
                return Err(CloudError::RevMismatch);
            }
        }
        journal::record(&file, &target, old, bytes)?;
        self.store(&target, bytes)?;
        fs::remove_file(file).map_err(local)?;
        Ok(Rev(sha256_hex(bytes)))
    }
    fn write_large(&self, path: &str, reader: &mut dyn Read, len: u64) -> Result<Rev, CloudError> {
        let target = self.resolve(path)?;
        let temp = self.scratch.file()?;
        let sha = copy_hashed(
            reader,
            &mut fs::File::create(&temp.0).map_err(local)?,
            self.deadline,
        )
        .map_err(local)?;
        if fs::metadata(&temp.0).map_err(local)?.len() != len {
            return Err(CloudError::Other("wrong upload length".into()));
        }
        self.import(&target, &temp.0, len)?;
        Ok(Rev(sha))
    }
    fn delete(&self, path: &str) -> Result<(), CloudError> {
        let target = self.resolve(path)?;
        self.recover(&target)?;
        self.tree.delete(&target, false, self.deadline)
    }
    fn delete_dir(&self, path: &str) -> Result<(), CloudError> {
        self.tree.delete(&self.resolve(path)?, true, self.deadline)
    }
}
#[cfg(test)]
#[path = "document_folder_provider_tests.rs"]
mod tests;
