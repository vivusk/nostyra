//! Account-lifetime I/O totals. Budgeted views share the underlying counters.
use crate::{CloudError, CloudStorageProvider, LateBlobPolicy, ListEntry, RequestBudget, Rev};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    num::NonZeroU64,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

type Totals = BTreeMap<&'static str, (u64, Duration)>;

/// A provider decorator that retains no file names or account identifiers.
pub struct TimedProvider {
    inner: Arc<dyn CloudStorageProvider>,
    totals: Arc<Mutex<Totals>>,
}
impl TimedProvider {
    /// Start counting calls, including failures.
    pub fn new(inner: Arc<dyn CloudStorageProvider>) -> Self {
        Self {
            inner,
            totals: Arc::default(),
        }
    }
    fn measure<T>(&self, name: &'static str, action: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = action();
        let elapsed = start.elapsed();
        let mut totals = self.totals.lock().unwrap_or_else(|e| e.into_inner());
        let (count, time) = totals.entry(name).or_default();
        *count += 1;
        *time += elapsed;
        result
    }
    /// Cumulative counts and microseconds since account creation.
    pub fn summary(&self) -> String {
        self.totals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(name, (count, time))| format!("{name}={count}/{}us", time.as_micros()))
            .collect::<Vec<_>>()
            .join(" ")
    }
}
impl CloudStorageProvider for TimedProvider {
    fn log_job(&self, elapsed: Duration) {
        tracing::info!(target:"cloud_sync", elapsed_us=elapsed.as_micros() as u64, totals=%self.summary(), "folder sync job");
    }
    fn late_blob_policy(&self) -> Option<LateBlobPolicy> {
        self.inner.late_blob_policy()
    }
    fn blob_gc_interval(&self) -> NonZeroU64 {
        self.inner.blob_gc_interval()
    }
    fn account_label(&self) -> String {
        self.inner.account_label()
    }
    fn budgeted(&self, budget: RequestBudget) -> Option<Arc<dyn CloudStorageProvider>> {
        Some(Arc::new(Self {
            inner: self.inner.budgeted(budget)?,
            totals: self.totals.clone(),
        }))
    }
    fn list(&self, dir: &str) -> Result<Vec<ListEntry>, CloudError> {
        self.measure("list", || self.inner.list(dir))
    }
    fn read(&self, path: &str) -> Result<(Vec<u8>, Rev), CloudError> {
        self.measure("read", || self.inner.read(path))
    }
    fn read_if_changed(
        &self,
        path: &str,
        known: Option<&Rev>,
    ) -> Result<Option<(Vec<u8>, Rev)>, CloudError> {
        self.measure("read_if_changed", || {
            self.inner.read_if_changed(path, known)
        })
    }
    fn read_to(&self, path: &str, out: &mut dyn Write) -> Result<Rev, CloudError> {
        self.measure("read_to", || self.inner.read_to(path, out))
    }
    fn write(&self, path: &str, bytes: &[u8], expect: Option<&Rev>) -> Result<Rev, CloudError> {
        let op = if path.contains("/blobs/") {
            "write_blob"
        } else {
            "write"
        };
        self.measure(op, || self.inner.write(path, bytes, expect))
    }
    fn write_large(&self, path: &str, reader: &mut dyn Read, len: u64) -> Result<Rev, CloudError> {
        self.measure("write_large", || self.inner.write_large(path, reader, len))
    }
    fn delete(&self, path: &str) -> Result<(), CloudError> {
        self.measure("delete", || self.inner.delete(path))
    }
    fn delete_dir(&self, dir: &str) -> Result<(), CloudError> {
        self.measure("delete_dir", || self.inner.delete_dir(dir))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{
        fake_cloud_provider::FakeCloudProvider, local_folder_provider::LocalFolderProvider,
    };
    #[test]
    fn shares_budgeted_counts_without_paths() {
        let dir = tempfile::tempdir().unwrap();
        let p = TimedProvider::new(Arc::new(LocalFolderProvider::new(dir.path())));
        let budget = RequestBudget::until(Instant::now() + Duration::from_secs(5));
        p.write("private", b"one", None).unwrap();
        p.read("private").unwrap();
        p.budgeted(budget).unwrap().read("private").unwrap();
        let summary = p.summary();
        assert!(
            summary.contains("write=1/")
                && summary.contains("read=2/")
                && !summary.contains("private")
        );
        let fake = TimedProvider::new(Arc::new(FakeCloudProvider::new()));
        assert!(fake.budgeted(budget).is_none());
    }
}
