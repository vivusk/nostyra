//! The memory stick: files by their path, in memory, and in a folder of the computer if there
//! is one. Names are looked up without regard to small and large letters, as on the stick of
//! the console, and written as they were first. All of them are as `names.rs` writes them.
//!
//! What a program writes is a draft until it closes the file. Only then it takes the place of
//! what was there. A draft that nobody closes is thrown away.
//!
//! `flush` brings files to the computer: first all of them under other names, then a list of
//! what is complete, then they take the places of the old ones, and at last goes what was
//! deleted. If it is interrupted before the list is there, all old files stay; afterwards, the
//! next start finishes it. What lies in the folder and is not known here is never touched.

use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::disc::Entry;
use crate::names::{escape, is_name, is_path, unescape, MOST_PARTS, UNFINISHED};

/// Everything that programs may have in memory of it. Saved games are far smaller.
pub const MOST_BYTES: usize = 64 << 20;
/// Files and directories, in a folder that somebody else has filled.
const MOST_FILES: usize = 8192;
/// The list of files that are complete under their other names, and its last line.
const COMPLETE: &str = "complete.nostyra.tmp";
const LAST_LINE: &str = "end";

const FULL: &str = "The memory stick is full.";
const BAD_NAME: &str = "The game wants to write a file with a name that cannot be used.";

/// What a program is writing.
struct Draft {
    bytes: Vec<u8>,
    time: u64,
    /// Something did not fit, so that this is not what the program wanted.
    is_broken: bool,
}

struct File {
    /// The whole path.
    name: String,
    /// The path in the folder of the computer, which may have been written by others.
    place: String,
    is_directory: bool,
    size: u32,
    /// The last change, in seconds since 1970 where the player lives.
    time: u64,
    /// `None` as long as nobody has read it.
    bytes: Option<Vec<u8>>,
    /// There is more than a draft.
    is_there: bool,
    /// The folder has it, or an older one.
    is_on_computer: bool,
    is_changed: bool,
    draft: Option<Draft>,
}

struct Deleted {
    place: String,
    is_directory: bool,
}

#[derive(Default)]
pub struct Stick {
    folder: Option<PathBuf>,
    files: BTreeMap<String, File>,
    /// What the folder still has.
    deleted: BTreeMap<String, Deleted>,
    /// What went wrong without harm for anything that a program has written.
    pub notice: Option<String>,
}

/// How a path is looked up.
fn key(name: &str) -> String {
    name.to_ascii_uppercase()
}

fn unfinished(place: &Path) -> PathBuf {
    let mut name = place.to_owned().into_os_string();
    name.push(UNFINISHED);
    name.into()
}

/// Writes a new file and waits until it is on the disk.
fn write_new(place: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // One may be left from before.
    let _ = fs::remove_file(place);
    let mut file = fs::File::create_new(place)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// What is in the way of a file or directory in the folder that nobody knows of yet. A link
/// could lead anywhere.
fn obstacle(folder: &Path, place: &str, is_known: bool, is_directory: bool) -> Option<String> {
    let mut path = folder.to_owned();
    let mut parts = place.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let is_last = parts.peek().is_none();
        let is_free = match fs::symlink_metadata(&path) {
            Ok(about) if !is_last || is_directory => about.is_dir(),
            Ok(about) => is_known && about.is_file(),
            Err(error) if error.kind() == ErrorKind::NotFound => return None,
            Err(_) => false,
        };
        if !is_free {
            return Some(format!(
                "There is something else in the place of {place} on the memory stick."
            ));
        }
    }
    None
}

impl Stick {
    /// Uses a folder of the computer from now on. `offset` is what the player's clock is ahead
    /// of the world's, in seconds.
    pub fn attach(&mut self, folder: &Path, offset: i64) {
        self.files.clear();
        self.deleted.clear();
        self.folder = Some(folder.to_owned());
        let finished = Self::finish(folder);
        self.look_into(folder, ["", ""], offset, finished.is_ok());
        self.notice = finished.err().map(|error| {
            format!("The last save could not be brought to the memory stick: {error}")
        });
    }

    /// Finishes a flush that was interrupted, or forgets it if nothing had taken its place
    /// yet.
    fn finish(folder: &Path) -> Result<(), String> {
        let list = folder.join(COMPLETE);
        let text = match fs::read_to_string(&list) {
            Ok(text) => text,
            // Not even the list was complete.
            Err(error) if error.kind() == ErrorKind::InvalidData => String::new(),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.to_string()),
        };
        let places: Vec<&str> = text.lines().collect();
        if let Some((&LAST_LINE, places)) = places.split_last() {
            for place in places {
                let name = escape(&unescape(place));
                let from = unfinished(&folder.join(place));
                if !is_path(&name) {
                    continue;
                }
                match fs::symlink_metadata(&from) {
                    Ok(about) if about.is_file() => {}
                    Ok(_) => continue,
                    // It has been moved.
                    Err(error) if error.kind() == ErrorKind::NotFound => continue,
                    Err(error) => return Err(error.to_string()),
                }
                obstacle(folder, place, true, false).map_or(Ok(()), Err)?;
                fs::rename(from, folder.join(place)).map_err(|error| error.to_string())?;
            }
        }
        fs::remove_file(list).map_err(|error| error.to_string())
    }

    /// `before` is the path of the folder, as a name and as a place.
    fn look_into(&mut self, folder: &Path, before: [&str; 2], offset: i64, cleans: bool) {
        let Ok(entries) = fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            let (Ok(kind), Ok(part)) = (entry.file_type(), entry.file_name().into_string()) else {
                continue;
            };
            if part.ends_with(UNFINISHED) {
                if cleans && kind.is_file() {
                    let _ = fs::remove_file(entry.path());
                }
                continue;
            }
            let last = escape(&unescape(&part));
            let [name, place] = [
                format!("{}{last}", before[0]),
                format!("{}{part}", before[1]),
            ];
            let is_ours = is_name(&last) && is_path(&name) && !self.files.contains_key(&key(&name));
            if !is_ours || kind.is_symlink() || self.files.len() >= MOST_FILES {
                continue;
            }
            let Ok(about) = entry.metadata() else {
                continue;
            };
            let size = if kind.is_dir() { 0 } else { about.len() };
            let size = size.min(u32::MAX.into()) as u32;
            let time = about.modified().ok();
            let time = time.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
            let time = time.map_or(0, |time| time.as_secs());
            let file = File {
                name: name.clone(),
                place: place.clone(),
                is_directory: kind.is_dir(),
                size,
                time: time.saturating_add_signed(offset),
                bytes: None,
                is_there: true,
                is_on_computer: true,
                is_changed: false,
                draft: None,
            };
            self.files.insert(key(&name), file);
            if kind.is_dir() && name.split('/').count() < MOST_PARTS {
                let before = [&*format!("{name}/"), &*format!("{place}/")];
                self.look_into(&entry.path(), before, offset, cleans);
            }
        }
    }

    /// The path in the folder for a new file. What has another way of writing there keeps it.
    fn place(&self, name: &str) -> String {
        let key = key(name);
        if let Some(file) = self.files.get(&key) {
            return file.place.clone();
        }
        if let Some(deleted) = self.deleted.get(&key) {
            return deleted.place.clone();
        }
        match name.rsplit_once('/') {
            Some((parent, last)) => format!("{}/{last}", self.place(parent)),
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

    /// Whether a file or directory can be made that is not there yet.
    fn check_new(&self, name: &str, is_directory: bool) -> Result<(), String> {
        let mut parent = name;
        while let Some((before, _)) = parent.rsplit_once('/') {
            parent = before;
            if self.is_file(parent) {
                return Err(BAD_NAME.to_owned());
            }
        }
        if !is_path(name) || self.files.contains_key(&key(name)) {
            return Err(BAD_NAME.to_owned());
        }
        if self.files.len() + MOST_PARTS > MOST_FILES {
            return Err(FULL.to_owned());
        }
        let is_known = self.deleted.contains_key(&key(name));
        let folder = self.folder.as_ref();
        let obstacle =
            folder.and_then(|folder| obstacle(folder, &self.place(name), is_known, is_directory));
        obstacle.map_or(Ok(()), Err)
    }

    fn insert(&mut self, name: &str, is_directory: bool, time: u64) -> &mut File {
        let key = key(name);
        let file = File {
            name: name.to_owned(),
            place: self.place(name),
            is_directory,
            size: 0,
            time,
            bytes: None,
            is_there: is_directory,
            is_on_computer: false,
            is_changed: is_directory,
            draft: None,
        };
        self.files.entry(key).or_insert(file)
    }

    /// Makes a directory and those that it is in.
    pub fn make_directory(&mut self, name: &str, time: u64) -> Result<(), String> {
        if self.is_directory(name) {
            return Ok(());
        }
        self.check_new(name, true)?;
        self.insert_parents(name, time);
        self.insert(name, true, time);
        Ok(())
    }

    fn insert_parents(&mut self, name: &str, time: u64) {
        if let Some((parent, _)) = name.rsplit_once('/') {
            if !self.is_directory(parent) {
                self.insert_parents(parent, time);
                self.insert(parent, true, time);
            }
        }
    }

    /// Makes a file, which is an empty draft. If there is one already, it gets such a draft.
    pub fn begin(&mut self, name: &str, time: u64) -> Result<(), String> {
        if !self.is_file(name) {
            self.check_new(name, false)?;
            self.insert_parents(name, time);
            self.insert(name, false, time);
        }
        if let Some(file) = self.files.get_mut(&key(name)) {
            file.draft = Some(Draft {
                bytes: Vec::new(),
                time,
                is_broken: false,
            });
        }
        Ok(())
    }

    /// Sees to it that there is room for `more` bytes in memory. What the computer has can be
    /// read again.
    fn make_room(&mut self, more: u64) -> bool {
        let is_kept = |file: &File| file.is_changed || !file.is_on_computer;
        let mut all = more;
        let mut kept = more;
        for file in self.files.values() {
            let bytes = file.bytes.as_ref().map_or(0, Vec::len) as u64;
            let draft = file.draft.as_ref().map_or(0, |draft| draft.bytes.len()) as u64;
            all += bytes + draft;
            kept += draft + if is_kept(file) { bytes } else { 0 };
        }
        if all > MOST_BYTES as u64 && kept <= MOST_BYTES as u64 {
            for file in self.files.values_mut().filter(|file| !is_kept(file)) {
                file.bytes = None;
            }
        }
        kept <= MOST_BYTES as u64
    }

    /// What is in a file, as far as programs have written it.
    fn bytes(&mut self, name: &str) -> Option<&[u8]> {
        let key = key(name);
        let file = self.files.get(&key).filter(|file| !file.is_directory)?;
        if file.draft.is_none() && file.bytes.is_none() {
            let place = self.folder.as_ref()?.join(&file.place);
            if !self.make_room(file.size.into()) {
                return None;
            }
            let bytes = fs::read(place).ok()?;
            let file = self.files.get_mut(&key)?;
            file.size = bytes.len() as u32;
            file.bytes = Some(bytes);
        }
        let file = self.files.get(&key)?;
        let draft = file.draft.as_ref().map(|draft| &draft.bytes);
        draft.or(file.bytes.as_ref()).map(|bytes| &bytes[..])
    }

    pub fn size(&self, name: &str) -> u32 {
        self.files.get(&key(name)).map_or(0, Self::size_of)
    }

    fn size_of(file: &File) -> u32 {
        let draft = file.draft.as_ref();
        draft.map_or(file.size, |draft| draft.bytes.len() as u32)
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

    /// Writes into the draft of a file. False if the file is not there, or if there is no room
    /// for it.
    pub fn write(&mut self, name: &str, at: u32, bytes: &[u8], time: u64) -> bool {
        let key = key(name);
        let Some(file) = self.files.get(&key).filter(|file| !file.is_directory) else {
            return false;
        };
        let has_draft = file.draft.is_some();
        let (old, end) = (
            Self::size_of(file).into(),
            u64::from(at) + bytes.len() as u64,
        );
        let more = if has_draft { 0 } else { old } + end.saturating_sub(old);
        let fits = end <= MOST_BYTES as u64 && self.make_room(more);
        let before = if has_draft || !fits {
            None
        } else {
            self.read_all(name)
        };
        let Some(file) = self.files.get_mut(&key) else {
            return false;
        };
        let is_broken = !has_draft && before.is_none();
        let draft = file.draft.get_or_insert_with(|| Draft {
            bytes: before.unwrap_or_default(),
            time,
            is_broken,
        });
        draft.is_broken |= !fits;
        draft.time = time;
        if draft.is_broken {
            return false;
        }
        let (start, end) = (at as usize, end as usize);
        if draft.bytes.len() < end {
            draft.bytes.resize(end, 0);
        }
        draft.bytes[start..end].copy_from_slice(bytes);
        true
    }

    /// The draft of a file takes its place, now that it is complete. False if it is not what
    /// the program wanted: then the old one stays.
    pub fn commit(&mut self, name: &str) -> bool {
        let Some(file) = self.files.get_mut(&key(name)) else {
            return false;
        };
        match file.draft.take() {
            Some(draft) if draft.is_broken => {
                self.discard_drafts_of(|_| false);
                false
            }
            Some(draft) => {
                (file.size, file.time) = (draft.bytes.len() as u32, draft.time);
                file.bytes = Some(draft.bytes);
                (file.is_there, file.is_changed) = (true, true);
                true
            }
            None => true,
        }
    }

    /// Nobody will complete what was begun.
    pub fn discard_drafts(&mut self) {
        self.discard_drafts_of(|file| file.draft.is_some());
    }

    fn discard_drafts_of(&mut self, is_meant: impl Fn(&File) -> bool) {
        self.files.retain(|_, file| {
            if is_meant(file) {
                file.draft = None;
            }
            file.is_there || file.draft.is_some()
        });
    }

    /// Puts whole files into their places, whatever was there: all of them, or none.
    pub fn put(&mut self, files: Vec<(String, Vec<u8>)>, time: u64) -> Result<(), String> {
        for (name, _) in &files {
            if !self.is_file(name) {
                self.check_new(name, false)?;
            }
        }
        if self.files.len() + files.len() + MOST_PARTS > MOST_FILES {
            return Err(FULL.to_owned());
        }
        let new: u64 = files.iter().map(|(_, bytes)| bytes.len() as u64).sum();
        // The old ones may go for it only if they are not all that there is.
        if !self.make_room(new) {
            return Err(FULL.to_owned());
        }
        for (name, bytes) in files {
            self.insert_parents(&name, time);
            let file = self.insert(&name, false, time);
            (file.size, file.time) = (bytes.len() as u32, time);
            (file.bytes, file.draft) = (Some(bytes), None);
            (file.is_there, file.is_changed) = (true, true);
        }
        Ok(())
    }

    fn delete(&mut self, name: &str) {
        let key = key(name);
        if let Some(file) = self.files.remove(&key) {
            if file.is_on_computer {
                let deleted = Deleted {
                    place: file.place,
                    is_directory: file.is_directory,
                };
                self.deleted.insert(key, deleted);
            }
        }
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let is_file = self.is_file(name);
        if is_file {
            self.delete(name);
        }
        is_file
    }

    /// Only an empty directory goes away.
    pub fn remove_directory(&mut self, name: &str) -> bool {
        let is_empty = !name.is_empty() && self.is_directory(name) && self.list(name).is_empty();
        if is_empty {
            self.delete(name);
        }
        is_empty
    }

    /// Only a file that nobody writes can have another name.
    pub fn rename(&mut self, from: &str, to: &str, time: u64) -> bool {
        let Some(file) = self.files.get(&key(from)) else {
            return false;
        };
        if file.is_directory || file.draft.is_some() {
            return false;
        }
        if key(from) == key(to) {
            return true;
        }
        if self.is_file(to) {
            return false;
        }
        let Some(bytes) = self.read_all(from) else {
            return false;
        };
        self.put(vec![(to.to_owned(), bytes)], time).is_ok() && self.remove(from)
    }

    fn entry(file: &File) -> Entry {
        let name = file.name.rsplit('/').next().unwrap_or("");
        Entry {
            name: name.to_owned(),
            sector: 0,
            size: Self::size_of(file),
            is_directory: file.is_directory,
            time: Some(file.draft.as_ref().map_or(file.time, |draft| draft.time)),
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
        let sizes = self
            .files
            .values()
            .map(|file| u64::from(Self::size_of(file)));
        sizes.map(|size| size.div_ceil(block) * block).sum()
    }

    /// Brings everything that has changed to the computer, but no drafts.
    pub fn flush(&mut self) -> Result<(), String> {
        let Some(folder) = self.folder.clone() else {
            return Ok(());
        };
        // What was complete before has to be there before anything new.
        Self::finish(&folder)
            .and_then(|()| self.write_changed(&folder))
            .map_err(|error| format!("The memory stick cannot be written: {error}"))?;
        // Those in a directory come after it in the order, and have to go before it.
        for (key, deleted) in std::mem::take(&mut self.deleted).into_iter().rev() {
            if self.files.get(&key).is_some_and(|file| file.is_on_computer) {
                continue;
            }
            let place = folder.join(&deleted.place);
            let done = if deleted.is_directory {
                fs::remove_dir(place)
            } else {
                fs::remove_file(place)
            };
            if let Err(error) = done {
                if error.kind() != ErrorKind::NotFound {
                    let place = deleted.place;
                    self.notice = Some(format!("{place} cannot be deleted: {error}"));
                }
            }
        }
        Ok(())
    }

    fn write_changed(&mut self, folder: &Path) -> Result<(), String> {
        let text = |error: std::io::Error| error.to_string();
        let mut files: Vec<(&String, &mut File)> = self.files.iter_mut().collect();
        files.retain(|(_, file)| file.is_changed);
        let mut news = Vec::new();
        let mut write = || {
            for (key, file) in &files {
                let is_known = file.is_on_computer || self.deleted.contains_key(*key);
                let obstacle = obstacle(folder, &file.place, is_known, file.is_directory);
                obstacle.map_or(Ok(()), Err)?;
                let place = folder.join(&file.place);
                if file.is_directory {
                    fs::create_dir_all(place).map_err(text)?;
                    continue;
                }
                if let Some(parent) = place.parent() {
                    fs::create_dir_all(parent).map_err(text)?;
                }
                let new = unfinished(&place);
                news.push(new.clone());
                write_new(&new, file.bytes.as_deref().unwrap_or(&[])).map_err(text)?;
            }
            if news.len() > 1 {
                let places = files.iter().filter(|(_, file)| !file.is_directory);
                let places = places.map(|(_, file)| &*file.place);
                let lines: Vec<&str> = places.chain([LAST_LINE]).collect();
                write_new(&folder.join(COMPLETE), lines.join("\n").as_bytes()).map_err(text)?;
            }
            Ok(())
        };
        let done = write();
        if done.is_err() {
            for new in news {
                let _ = fs::remove_file(new);
            }
            let _ = fs::remove_file(folder.join(COMPLETE));
            return done;
        }
        for (_, file) in &mut files {
            if !file.is_directory {
                let place = folder.join(&file.place);
                fs::rename(unfinished(&place), place).map_err(text)?;
            }
            (file.is_on_computer, file.is_changed) = (true, false);
        }
        let _ = fs::remove_file(folder.join(COMPLETE));
        Ok(())
    }
}

impl Drop for Stick {
    fn drop(&mut self) {
        self.discard_drafts();
        // Nobody is left who could be told.
        let _ = self.flush();
    }
}

#[cfg(test)]
#[path = "stick_tests.rs"]
#[allow(clippy::expect_used)]
mod tests;
#[cfg(test)]
pub use tests::Folder;
