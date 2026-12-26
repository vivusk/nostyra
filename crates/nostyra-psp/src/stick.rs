//! The memory stick: files by their path, in memory, and in a folder of the computer if there
//! is one. Names are looked up without regard to small and large letters, as on the stick of
//! the console, and written as they were first.
//!
//! A file goes to the computer as a whole and in two steps, so that at any time either the old
//! or the new one is there.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::disc::Entry;

/// Everything that programs may have in memory of it. Saved games are far smaller.
pub const MOST_BYTES: usize = 64 << 20;
/// Files and directories, and how deep they may be, in a folder that somebody else has filled.
const MOST_FILES: usize = 8192;
const MOST_DEPTH: usize = 8;
/// Of a path. It has to fit into a [`Handle`](crate::system::Handle).
pub const MOST_NAME: usize = 127;
/// At the end of the names of files that are not complete yet.
const UNFINISHED: &str = ".nostyra-tmp";

struct File {
    /// The whole path, as it is written.
    name: String,
    is_directory: bool,
    size: u32,
    /// The last change, in seconds since 1970 where the player lives.
    time: u64,
    /// `None` as long as nobody has read it.
    bytes: Option<Vec<u8>>,
    is_changed: bool,
}

#[derive(Default)]
pub struct Stick {
    folder: Option<PathBuf>,
    /// The last time that something was to be written there, it did not work.
    pub has_failed: bool,
    files: BTreeMap<String, File>,
}

/// How a path is looked up.
fn key(name: &str) -> String {
    name.to_ascii_uppercase()
}

/// Whether a part of a path is a name on all kinds of computers, and no way out of the folder.
fn is_name(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
    let is_device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    let is_bad = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    !part.is_empty() && !part.ends_with(['.', ' ']) && !part.contains(is_bad) && !is_device
}

pub fn is_path(name: &str) -> bool {
    name.len() <= MOST_NAME && name.split('/').all(is_name)
}

impl Stick {
    /// Uses a folder of the computer from now on. `offset` is what the player's clock is ahead
    /// of the world's, in seconds.
    pub fn attach(&mut self, folder: &Path, offset: i64) {
        self.files.clear();
        self.folder = Some(folder.to_owned());
        self.look_into(folder, "", offset, 0);
    }

    fn look_into(&mut self, folder: &Path, before: &str, offset: i64, depth: usize) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            let (Ok(kind), Ok(part)) = (entry.file_type(), entry.file_name().into_string()) else {
                continue;
            };
            let name = format!("{before}{part}");
            let is_ours = is_path(&name) && !name.ends_with(UNFINISHED);
            if !is_ours || kind.is_symlink() || self.files.len() >= MOST_FILES {
                continue;
            }
            let Ok(about) = entry.metadata() else {
                continue;
            };
            let time = about.modified().ok();
            let time = time.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
            let time = time.map_or(0, |time| time.as_secs());
            let file = File {
                name: name.clone(),
                is_directory: kind.is_dir(),
                size: about.len().min(u32::MAX.into()) as u32,
                time: time.saturating_add_signed(offset),
                bytes: None,
                is_changed: false,
            };
            self.files.insert(key(&name), file);
            if kind.is_dir() && depth < MOST_DEPTH {
                self.look_into(&entry.path(), &format!("{name}/"), offset, depth + 1);
            }
        }
    }

    fn place(&self, name: &str) -> Option<PathBuf> {
        self.folder.as_ref().map(|folder| folder.join(name))
    }

    /// The path as it will be written: directories that are there keep their names.
    fn written(&self, name: &str) -> String {
        match name.rsplit_once('/') {
            Some((parent, last)) => {
                let known = self.files.get(&key(parent));
                let parent = known.map_or_else(|| self.written(parent), |file| file.name.clone());
                format!("{parent}/{last}")
            }
            None => name.to_owned(),
        }
    }

    pub fn is_file(&self, name: &str) -> bool {
        let file = self.files.get(&key(name));
        file.is_some_and(|file| !file.is_directory)
    }

    pub fn is_directory(&self, name: &str) -> bool {
        let file = self.files.get(&key(name));
        name.is_empty() || file.is_some_and(|file| file.is_directory)
    }

    /// Makes a directory and those that it is in. False if that cannot be.
    pub fn make_directory(&mut self, name: &str, time: u64) -> bool {
        if name.is_empty() || self.is_directory(name) {
            return true;
        }
        if self.is_file(name) || !is_path(name) || self.files.len() >= MOST_FILES {
            return false;
        }
        if let Some((parent, _)) = name.rsplit_once('/') {
            if !self.make_directory(parent, time) {
                return false;
            }
        }
        let file = File {
            name: self.written(name),
            is_directory: true,
            size: 0,
            time,
            bytes: None,
            is_changed: true,
        };
        self.files.insert(key(name), file);
        true
    }

    /// Makes an empty file, if there is none yet. False if that cannot be.
    pub fn make_file(&mut self, name: &str, time: u64) -> bool {
        if self.is_file(name) {
            return true;
        }
        let parent = name.rsplit_once('/').map_or("", |(parent, _)| parent);
        let is_possible = is_path(name)
            && !self.is_directory(name)
            && self.files.len() < MOST_FILES
            && self.make_directory(parent, time);
        if is_possible {
            let file = File {
                name: self.written(name),
                is_directory: false,
                size: 0,
                time,
                bytes: Some(Vec::new()),
                is_changed: true,
            };
            self.files.insert(key(name), file);
        }
        is_possible
    }

    /// Sees to it that a file can have `more` bytes in memory. What the computer has can be read
    /// again.
    fn make_room(&mut self, more: usize) -> bool {
        let in_memory = |files: &BTreeMap<String, File>| {
            let sizes = files
                .values()
                .map(|file| file.bytes.as_ref().map_or(0, Vec::len));
            sizes.sum::<usize>()
        };
        if in_memory(&self.files) + more > MOST_BYTES && self.folder.is_some() {
            for file in self.files.values_mut().filter(|file| !file.is_changed) {
                file.bytes = None;
            }
        }
        in_memory(&self.files) + more <= MOST_BYTES
    }

    fn bytes(&mut self, name: &str) -> Option<&mut Vec<u8>> {
        let key = key(name);
        let file = self.files.get(&key).filter(|file| !file.is_directory)?;
        if file.bytes.is_none() {
            let (place, size) = (self.place(&file.name)?, file.size as usize);
            if !self.make_room(size) {
                return None;
            }
            let bytes = std::fs::read(place).ok()?;
            let file = self.files.get_mut(&key)?;
            file.size = bytes.len() as u32;
            file.bytes = Some(bytes);
        }
        self.files.get_mut(&key)?.bytes.as_mut()
    }

    pub fn size(&self, name: &str) -> u32 {
        self.files.get(&key(name)).map_or(0, |file| file.size)
    }

    /// `None` if the file cannot be read.
    pub fn read(&mut self, name: &str, at: u32, size: u32) -> Option<Vec<u8>> {
        let file = self.bytes(name)?;
        let start = (at as usize).min(file.len());
        let size = (size as usize).min(file.len() - start);
        Some(file[start..start + size].to_vec())
    }

    pub fn read_all(&mut self, name: &str) -> Option<Vec<u8>> {
        self.read(name, 0, u32::MAX)
    }

    /// False if the file is not there, or if there is no room for it.
    pub fn write(&mut self, name: &str, at: u32, bytes: &[u8], time: u64) -> bool {
        let at = at as usize;
        let Some(old) = self.bytes(name).map(|file| file.len()) else {
            return false;
        };
        let Some(end) = at.checked_add(bytes.len()).filter(|&end| end <= MOST_BYTES) else {
            return false;
        };
        if let Some(file) = self.files.get_mut(&key(name)) {
            // It must not be forgotten for its own sake.
            file.is_changed = true;
        }
        if !self.make_room(end.saturating_sub(old)) {
            return false;
        }
        let Some(file) = self.files.get_mut(&key(name)) else {
            return false;
        };
        let content = file.bytes.get_or_insert_default();
        if content.len() < end {
            content.resize(end, 0);
        }
        content[at..end].copy_from_slice(bytes);
        file.size = content.len() as u32;
        file.time = time;
        true
    }

    /// Makes a file empty.
    pub fn clear(&mut self, name: &str, time: u64) {
        if let Some(file) = self.files.get_mut(&key(name)) {
            if !file.is_directory {
                (file.bytes, file.size) = (Some(Vec::new()), 0);
                (file.time, file.is_changed) = (time, true);
            }
        }
    }

    /// Puts `bytes` into a file, whatever was there.
    pub fn put(&mut self, name: &str, bytes: &[u8], time: u64) -> bool {
        if !self.make_file(name, time) {
            return false;
        }
        self.clear(name, time);
        self.write(name, 0, bytes, time)
    }

    pub fn remove(&mut self, name: &str) -> bool {
        if !self.is_file(name) {
            return false;
        }
        let file = self.files.remove(&key(name));
        // It may never have been written.
        if let Some(place) = file.and_then(|file| self.place(&file.name)) {
            let _ = std::fs::remove_file(place);
        }
        true
    }

    /// Only an empty directory goes away.
    pub fn remove_directory(&mut self, name: &str) -> bool {
        if name.is_empty() || !self.is_directory(name) || !self.list(name).is_empty() {
            return false;
        }
        let file = self.files.remove(&key(name));
        if let Some(place) = file.and_then(|file| self.place(&file.name)) {
            let _ = std::fs::remove_dir(place);
        }
        true
    }

    pub fn rename(&mut self, from: &str, to: &str, time: u64) -> bool {
        if key(from) == key(to) {
            return self.is_file(from);
        }
        if self.is_file(to) || !self.is_file(from) {
            return false;
        }
        let Some(bytes) = self.read_all(from) else {
            return false;
        };
        // The old one goes when the new one is there.
        self.put(to, &bytes, time) && self.flush().is_ok() && self.remove(from)
    }

    fn entry(file: &File) -> Entry {
        let name = file.name.rsplit('/').next().unwrap_or("");
        Entry {
            name: name.to_owned(),
            sector: 0,
            size: file.size,
            is_directory: file.is_directory,
            time: Some(file.time),
        }
    }

    pub fn look(&self, name: &str) -> Option<Entry> {
        if name.is_empty() {
            return Some(Entry {
                is_directory: true,
                ..Entry::default()
            });
        }
        self.files.get(&key(name)).map(Self::entry)
    }

    /// What is in a directory, in the order of the names.
    pub fn list(&self, name: &str) -> Vec<Entry> {
        let start = if name.is_empty() {
            String::new()
        } else {
            key(name) + "/"
        };
        let files = self.files.range(start.clone()..);
        let files = files.take_while(|(key, _)| key.starts_with(&start));
        files
            .filter(|(key, _)| !key[start.len()..].contains('/'))
            .map(|(_, file)| Self::entry(file))
            .collect()
    }

    /// Bytes of all files, by blocks of `block` bytes.
    pub fn used(&self, block: u64) -> u64 {
        let sizes = self.files.values().map(|file| u64::from(file.size));
        sizes.map(|size| size.div_ceil(block) * block).sum()
    }

    /// Writes everything that has changed to the computer: first all new files under other
    /// names, then those take the place of the old ones.
    pub fn flush(&mut self) -> Result<(), String> {
        let Some(folder) = self.folder.clone() else {
            return Ok(());
        };
        let mut changed: Vec<&mut File> =
            self.files.values_mut().filter(|f| f.is_changed).collect();
        if changed.is_empty() {
            return Ok(());
        }
        let mut finished = Vec::new();
        let done = changed.iter().try_for_each(|file| {
            let place = folder.join(&file.name);
            if file.is_directory {
                return std::fs::create_dir_all(place);
            }
            if let Some(parent) = place.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut new = place.clone().into_os_string();
            new.push(UNFINISHED);
            let new = PathBuf::from(new);
            finished.push((new.clone(), place));
            let mut to = std::fs::File::create(&new)?;
            to.write_all(file.bytes.as_deref().unwrap_or(&[]))?;
            to.sync_all()
        });
        let done = done.and_then(|()| {
            let mut pairs = finished.iter();
            pairs.try_for_each(|(new, place)| std::fs::rename(new, place))
        });
        self.has_failed = done.is_err();
        if let Err(error) = done {
            for (new, _) in &finished {
                let _ = std::fs::remove_file(new);
            }
            return Err(format!("The memory stick cannot be written: {error}"));
        }
        for file in &mut changed {
            file.is_changed = false;
        }
        Ok(())
    }
}

impl Drop for Stick {
    fn drop(&mut self) {
        // Nobody is left who could be told.
        let _ = self.flush();
    }
}

#[cfg(test)]
#[path = "stick_tests.rs"]
#[allow(clippy::expect_used)]
mod tests;
