//! The copies of the saves on a PSP memory stick before another core plays the game
//! (`backup_before_core_switch`). A save is copied as a whole, and only if there is no copy
//! of any of its files for that core yet.
//!
//! The copies lie directly in the save folder. Cloud sync leaves them out there in every
//! version of the app, no core takes them for a part of the stick, and the plan sees from
//! them that the core has played. Their names are the paths with `%2F` for `/`, and `%25`
//! for `%` where that would otherwise read as one of the two:
//! `PSP%2FSAVEDATA%2F<dir>%2F<file>.before-import-<core id>[-<account>]`.
//!
//! All files of a save are first copied under temporary names (`<copy>.tmp`), and only when
//! the last one is on the disk they get their real names. So temporary files without a copy
//! of the same save are the rest of an attempt that did not get that far, and those beside
//! one are complete and only have to be renamed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::atomic_file_copy::copy_to_disk;
use crate::memory_stick_saves::{
    may_hold_stick_saves, stick_save_key, CORE_STICK_WRITE, UNFINISHED_STICK_FILE_ENDING,
    WEB_STICK_WRITE,
};

const TEMPORARY: &str = ".tmp";

/// Path of a file on the stick and the name of its copy.
type Copy = (String, String);

/// What was done for the saves on the stick.
#[derive(Default)]
pub(crate) struct StickBackup {
    /// The copies made now.
    pub(crate) copies: Vec<PathBuf>,
    /// The last error. The saves that it does not concern are copied all the same.
    pub(crate) failed: Option<io::Error>,
}

impl StickBackup {
    /// Copies every save that has no copy ending in `suffix` yet. `names`: the files
    /// directly in `saves_dir`.
    pub(crate) fn make(saves_dir: &Path, names: &[String], suffix: &str) -> Self {
        let mut backup = Self::default();
        let due = backup
            .settle_last_attempt(saves_dir, names, suffix)
            .and_then(|copied| backup.due_saves(saves_dir, names, suffix, &copied));
        match due {
            Ok(saves) => saves
                .iter()
                .for_each(|save| backup.copy_save(saves_dir, save)),
            Err(err) => backup.failed = Some(err),
        }
        backup
    }

    /// Finishes or removes what an interrupted attempt has left. Returns the saves that
    /// have a copy.
    fn settle_last_attempt(
        &mut self,
        saves_dir: &Path,
        names: &[String],
        suffix: &str,
    ) -> io::Result<BTreeSet<String>> {
        let save_of = |copy: &str| stick_save_key(&stick_path(copy.strip_suffix(suffix)?));
        let copied: BTreeSet<String> = names.iter().filter_map(|name| save_of(name)).collect();
        for name in names {
            let Some(copy) = name.strip_suffix(TEMPORARY) else {
                continue;
            };
            let Some(save) = save_of(copy) else {
                continue;
            };
            let (from, to) = (saves_dir.join(name), saves_dir.join(copy));
            if !copied.contains(&save) {
                fs::remove_file(from)?;
            } else if !to.exists() {
                fs::rename(from, &to)?;
                self.copies.push(to);
            }
        }
        Ok(copied)
    }

    /// The saves without a copy. One that is half written is none to go back to: it stays
    /// out, which is an error, and is copied at the next start after it has been finished.
    fn due_saves(
        &mut self,
        saves_dir: &Path,
        names: &[String],
        suffix: &str,
        copied: &BTreeSet<String>,
    ) -> io::Result<Vec<Vec<Copy>>> {
        let mut paths = Vec::new();
        list_stick_files(saves_dir, "", &mut paths)?;
        let mut saves: BTreeMap<String, Vec<Copy>> = BTreeMap::new();
        let mut unfinished = BTreeSet::new();
        for path in paths {
            let Some(save) = stick_save_key(&path).filter(|save| !copied.contains(save)) else {
                continue;
            };
            if has_ending(&path, UNFINISHED_STICK_FILE_ENDING) {
                unfinished.insert(save);
            } else {
                let copy = format!("{}{suffix}", copy_name(&path));
                saves.entry(save).or_default().push((path, copy));
            }
        }
        // Without its list the core had not touched the old files yet: they are whole. The
        // page's journal does not say here which saves it is about.
        let is_there = |name: &str| names.iter().any(|there| there.eq_ignore_ascii_case(name));
        let (core, web) = (is_there(CORE_STICK_WRITE), is_there(WEB_STICK_WRITE));
        saves.retain(|save, _| {
            let is_whole = !web && !(core && unfinished.contains(save));
            if !is_whole {
                let text = format!("{save} was interrupted while it was written");
                self.failed = Some(io::Error::other(text));
            }
            is_whole
        });
        Ok(saves.into_values().collect())
    }

    fn copy_save(&mut self, saves_dir: &Path, save: &[Copy]) {
        let temporary = |copy: &str| saves_dir.join(format!("{copy}{TEMPORARY}"));
        for (path, copy) in save {
            if let Err(err) = copy_to_disk(&saves_dir.join(path), &temporary(copy)) {
                for (_, copy) in save {
                    let _ = fs::remove_file(temporary(copy)); // else the next attempt does it
                }
                let text = format!("cannot copy {path}: {err}");
                self.failed = Some(io::Error::new(err.kind(), text));
                return;
            }
        }
        for (_, copy) in save {
            let to = saves_dir.join(copy);
            match fs::rename(temporary(copy), &to) {
                Ok(()) => self.copies.push(to),
                Err(err) => self.failed = Some(err), // renamed at the next attempt
            }
        }
    }
}

/// Paths of the files in `dir` and in the folders below it that saves can lie in. Links are
/// left out like in our core and in cloud sync: they could lead anywhere, and our core
/// writes nothing through them.
pub(crate) fn list_stick_files(
    dir: &Path,
    before: &str,
    paths: &mut Vec<String>,
) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue; // not a name of the stick
        };
        let path = format!("{before}{name}");
        let kind = entry.file_type()?;
        if kind.is_file() {
            paths.push(path);
        } else if kind.is_dir() && may_hold_stick_saves(&path) {
            list_stick_files(&entry.path(), &format!("{path}/"), paths)?;
        }
    }
    Ok(())
}

/// `path` as one file name; [`stick_path`] reads it back.
fn copy_name(path: &str) -> String {
    path.replace("%25", "%2525")
        .replace("%2F", "%252F")
        .replace('/', "%2F")
}

fn stick_path(copy_name: &str) -> String {
    copy_name.replace("%2F", "/").replace("%25", "%")
}

pub(crate) fn has_ending(path: &str, ending: &str) -> bool {
    path.to_ascii_lowercase().ends_with(ending)
}

#[cfg(test)]
#[path = "memory_stick_backup_tests.rs"]
mod tests;
