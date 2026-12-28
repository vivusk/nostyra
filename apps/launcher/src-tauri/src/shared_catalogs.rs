//! The game databases of all systems, shared by the jobs that identify games (scan, reading
//! hashes, metadata) and freed with the last of them: together they take tens of megabytes, and
//! outside these jobs nothing reads them.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

use game_library::SystemCatalogs;

use crate::app_state::lock;

#[derive(Debug, Default)]
pub struct SharedCatalogs {
    /// `<resources>/libretro-database`; `None` = no data.
    database_dir: Option<PathBuf>,
    in_use: Mutex<Weak<SystemCatalogs>>,
}

impl SharedCatalogs {
    pub fn new(database_dir: Option<PathBuf>) -> Self {
        Self {
            database_dir,
            in_use: Mutex::default(),
        }
    }

    /// The catalogs for a job, which keeps the result until its end. Each system still loads
    /// on first use, and only once for jobs that overlap.
    pub fn open(&self) -> Arc<SystemCatalogs> {
        let mut in_use = lock(&self.in_use);
        if let Some(catalogs) = in_use.upgrade() {
            return catalogs;
        }
        let catalogs = Arc::new(SystemCatalogs::new(self.database_dir.clone()));
        *in_use = Arc::downgrade(&catalogs);
        catalogs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_jobs_share_what_the_last_one_frees() {
        let catalogs = SharedCatalogs::default();
        let (scan, hashing) = (catalogs.open(), catalogs.open());
        scan.get("snes");
        assert!(hashing.is_loaded("snes"));
        drop(scan);
        assert!(catalogs.open().is_loaded("snes"));
        drop(hashing);
        assert!(!catalogs.open().is_loaded("snes"));
    }
}
