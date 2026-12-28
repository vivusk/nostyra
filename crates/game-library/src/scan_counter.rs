//! Progress of a scan, file by file.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::folder_scanner::DiscoveredFile;
use crate::library_scan_job::ScanProgress;

/// Progress is reported at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// Counts the files of one folder from several threads.
pub(crate) struct ScanCounter<'a> {
    progress: &'a (dyn Fn(&ScanProgress) + Sync),
    state: Mutex<(ScanProgress, Instant)>,
}

impl<'a> ScanCounter<'a> {
    /// `done` of the folder's `total` files need no work.
    pub(crate) fn new(
        progress: &'a (dyn Fn(&ScanProgress) + Sync),
        folder: &str,
        total: usize,
        done: usize,
    ) -> Self {
        let state = ScanProgress {
            folder_path: folder.to_owned(),
            files_total: total,
            files_done: done,
            current_path: None,
        };
        progress(&state);
        Self {
            progress,
            state: Mutex::new((state, Instant::now())),
        }
    }

    pub(crate) fn add(&self, file: &DiscoveredFile) {
        let mut state = self.lock();
        state.0.files_done += 1;
        state.0.current_path = Some(file.path.clone());
        if state.1.elapsed() >= PROGRESS_EVERY {
            state.1 = Instant::now();
            // Under the lock, so the count never goes back.
            (self.progress)(&state.0);
        }
    }

    pub(crate) fn finish(&self) {
        (self.progress)(&self.lock().0);
    }

    fn lock(&self) -> MutexGuard<'_, (ScanProgress, Instant)> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
