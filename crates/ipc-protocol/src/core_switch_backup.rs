//! A copy of a game's in-game save before a core touches it that has not played the
//! game before, once another core has. Cores of one system share these files, and some
//! read and write them by themselves, so the copy is made before the core is loaded.
//!
//! The copies are named `<file>.before-import-<core id>[-<account>]`: cloud sync leaves
//! such names out in every version of the app. Nobody who stays with the standard core
//! gets any, except on a device where another core played before the first sign-in: each
//! account gets one then. Nothing here overwrites or removes a file.
//!
//! A save on a PSP memory stick is several files, which are copied all together or not at
//! all (`memory_stick_backup`), into the same folder and with the same ending.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::atomic_file_copy::copy_atomically;
use crate::core_switch_plan::{copy_suffix, plan_core_switch_backup};
use crate::memory_stick_backup::StickBackup;

/// What [`backup_before_core_switch`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoreSwitchBackup {
    /// The copies made now, without the empty marker for a game that has no save.
    pub copies: Vec<PathBuf>,
    /// The core has not been started with this game since another one could play it.
    /// Otherwise the copies may hold its own work.
    pub first_start: bool,
}

/// Copies every in-game save file of `saves_dir` that has no copy for `core_id` yet, if
/// `core_id` is not the system's standard core, or one of `other_core_ids` (the system's
/// other cores) has played the game before. `account`: the copies belong to this
/// account, for devices where several share the folder. What another core did there before
/// the first sign-in counts for every account: whose save it became cannot be told.
///
/// After an error the other files are still copied; the failed one is tried again the
/// next time. The core may be started all the same, so its marker is left then, too, if
/// there is no copy that shows it.
///
/// A core that writes a new kind of save file gets one needless copy of its own work at
/// its next start. That is the price for never missing one: who wrote a file cannot be
/// told from the file.
pub fn backup_before_core_switch(
    saves_dir: &Path,
    core_id: &str,
    standard_core_id: &str,
    other_core_ids: &[&str],
    account: Option<&str>,
) -> io::Result<CoreSwitchBackup> {
    let names = file_names(saves_dir)?;
    let plan = plan_core_switch_backup(&names, core_id, standard_core_id, other_core_ids, account);
    let Some(plan) = plan else {
        return Ok(CoreSwitchBackup::default());
    };
    let marker = saves_dir.join(&plan.marker);
    let first_start = plan.first_start;
    let stick = StickBackup::make(saves_dir, &names, &copy_suffix(core_id, account));
    let (mut copies, mut failed) = (stick.copies, stick.failed);
    if first_start && plan.copies.is_empty() && copies.is_empty() && failed.is_none() {
        fs::write(&marker, [])?;
    }
    for (name, copy) in &plan.copies {
        let copy = saves_dir.join(copy);
        match copy_atomically(&saves_dir.join(name), &copy) {
            Ok(()) => copies.push(copy),
            Err(err) => failed = Some(err),
        }
    }
    let Some(err) = failed else {
        return Ok(CoreSwitchBackup {
            copies,
            first_start,
        });
    };
    if first_start && copies.is_empty() {
        let _ = fs::write(&marker, []); // best effort: `err` is what the caller must know
    }
    Err(err)
}

/// Names of the files (not folders) directly in `dir`, sorted; a missing folder has none.
fn file_names(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(dir) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.path().is_file() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
#[path = "core_switch_backup_tests.rs"]
mod tests;
