//! A copy of a game's in-game save before a core touches it that has not played the
//! game before, once another core has. Cores of one system share these files, and some
//! read and write them by themselves, so the copy is made before the core is loaded.
//!
//! The copies are named `<file>.before-import-<core id>[-<account>]`: cloud sync leaves
//! such names out in every version of the app. Nobody who stays with the default core
//! gets any, except on a device where another core played before the first sign-in: each
//! account gets one then. Nothing here overwrites or removes a file.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::atomic_file_copy::copy_atomically;
use crate::shared_data_paths::{
    CONTENT_EEPROM_FILE_NAME, OWN_CLOCK_FILE_NAME, RTC_FILE_NAME, SECOND_CARD_FILE_NAME,
    SRAM_FILE_NAME,
};

const SAVE_FILES: [&str; 5] = [
    SRAM_FILE_NAME,
    RTC_FILE_NAME,
    OWN_CLOCK_FILE_NAME,
    CONTENT_EEPROM_FILE_NAME,
    SECOND_CARD_FILE_NAME,
];
/// Files a core names after the ROM.
const SAVE_ENDINGS: [&str; 2] = [".eeprom128", ".eeprom256"];
/// Stands in for the copies when the game had no save yet or none could be copied: it
/// still tells the default core, when the player returns to it, that another core has
/// played.
const NO_SAVE: &str = "no-save";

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
/// `core_id` is not the system's default core, or one of `other_core_ids` (the system's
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
    default_core_id: &str,
    other_core_ids: &[&str],
    account: Option<&str>,
) -> io::Result<CoreSwitchBackup> {
    let suffix = |id: &str, account: Option<&str>| match account {
        Some(account) => format!(".before-import-{id}-{account}"),
        None => format!(".before-import-{id}"),
    };
    let names = file_names(saves_dir)?;
    let played = |id: &str, account: Option<&str>| {
        let suffix = suffix(id, account);
        names.iter().any(|name| name.ends_with(&suffix))
    };
    let mut others = other_core_ids.iter();
    if core_id == default_core_id && !others.any(|id| played(id, account) || played(id, None)) {
        return Ok(CoreSwitchBackup::default());
    }
    let first_start = !played(core_id, account);
    let suffix = suffix(core_id, account);
    let marker = saves_dir.join(format!("{NO_SAVE}{suffix}"));
    let saves: Vec<&String> = names.iter().filter(|name| is_save_file(name)).collect();
    if saves.is_empty() && first_start {
        fs::write(&marker, [])?;
    }
    let (mut copies, mut failed) = (Vec::new(), None);
    for name in saves {
        let copy = format!("{name}{suffix}");
        if names.contains(&copy) {
            continue;
        }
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

fn is_save_file(name: &str) -> bool {
    SAVE_FILES.contains(&name)
        || (!name.starts_with('.') && SAVE_ENDINGS.iter().any(|end| name.ends_with(end)))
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
