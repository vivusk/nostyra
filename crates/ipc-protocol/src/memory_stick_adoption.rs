//! Takes the saves on a PSP memory stick over into the folder of an account, when a phone
//! gets its first one. A save goes there as a whole: its files are copied beside the stick
//! first, and then its folder takes its place in one step. What is interrupted is done
//! again: the saves it was copied from stay.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;
use std::time::SystemTime;

use crate::atomic_file_copy::copy_to_disk;
use crate::memory_stick_backup::{has_ending, list_stick_files};
use crate::memory_stick_saves::{memory_stick_save, stick_save_key, UNFINISHED_STICK_FILE_ENDING};

/// The folder of the unfinished copies. Our core passes over this ending, too.
const COPIES: &str = "adopted.nostyra.tmp";

/// Files by the save they belong to (`stick_save_key`).
type Saves = BTreeMap<String, Vec<String>>;

/// Copies the saves of the stick in `from` to the one in `to`. Nobody has played there yet:
/// a save that is there comes from an attempt before that did not get to its end, and is
/// replaced if the player has saved again since.
pub fn adopt_stick_saves(from: &Path, to: &Path) -> io::Result<()> {
    let (saves, there) = (saves_in(from)?, saves_in(to)?);
    let copies = to.join(COPIES);
    remove_folder(&copies)?;
    for (save, paths) in &saves {
        let old = there.get(save);
        if old.is_some_and(|old| newest(to, old) >= newest(from, paths)) {
            continue;
        }
        let new = copies.join("new");
        for path in paths {
            let copy = new.join(path);
            make_parent(&copy)?;
            copy_to_disk(&from.join(path), &copy)?;
        }
        for folder in old.into_iter().flat_map(|old| folders(old)) {
            move_folder(&to.join(folder), &copies.join("old").join(folder))?;
        }
        for folder in folders(paths) {
            move_folder(&new.join(folder), &to.join(folder))?;
        }
    }
    remove_folder(&copies)
}

fn saves_in(dir: &Path) -> io::Result<Saves> {
    let mut paths = Vec::new();
    list_stick_files(dir, "", &mut paths)?;
    let mut saves = Saves::new();
    for path in paths {
        if has_ending(&path, UNFINISHED_STICK_FILE_ENDING) {
            continue;
        }
        if let Some(save) = stick_save_key(&path) {
            saves.entry(save).or_default().push(path);
        }
    }
    Ok(saves)
}

/// The folders of one save: more than one if its name is there in letters of another size.
fn folders(paths: &[String]) -> BTreeSet<&str> {
    paths.iter().filter_map(|p| memory_stick_save(p)).collect()
}

/// When the save was written. Copies keep the times of their files.
fn newest(dir: &Path, paths: &[String]) -> Option<SystemTime> {
    let time = |path: &String| fs::metadata(dir.join(path)).ok()?.modified().ok();
    paths.iter().filter_map(time).max()
}

fn make_parent(path: &Path) -> io::Result<()> {
    path.parent().map_or(Ok(()), fs::create_dir_all)
}

fn move_folder(from: &Path, to: &Path) -> io::Result<()> {
    make_parent(to)?;
    fs::rename(from, to)
}

fn remove_folder(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[path = "memory_stick_adoption_tests.rs"]
mod tests;
