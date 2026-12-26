//! The memory stick without a folder of the computer: a web page keeps the files.
//!
//! What it gets at any time between two frames is complete. Drafts are not in it, and all
//! that a program changes with one call (a save with its pictures, a new name) is changed
//! together.

use nostyra_core_kit::KeptFile;

use super::{key, File, Stick, MOST_BYTES, MOST_FILES};
use crate::names::{escape, is_name, is_path, unescape, MOST_PARTS};

const TOO_MUCH: &str = "The saves of this game do not fit on the memory stick.";

impl File {
    fn is_complete(&self) -> bool {
        self.is_there && !self.is_directory
    }
}

impl Stick {
    /// How often complete files have changed. Always 0 with a folder.
    pub fn version(&self) -> u32 {
        self.version
    }

    /// `flush`, if there is no folder.
    pub(super) fn count_changes(&mut self) {
        let (mut count, mut is_changed) = (0, false);
        for file in self.files.values_mut() {
            let is_new = std::mem::take(&mut file.is_changed);
            if file.is_complete() {
                count += 1;
                is_changed |= is_new;
            }
        }
        // One that was deleted has left nothing else behind.
        if is_changed || count != self.count {
            (self.version, self.count) = (self.version.wrapping_add(1), count);
        }
    }

    /// All that is complete, if there is no folder.
    pub fn complete_files(&self) -> Vec<KeptFile<'_>> {
        let files = self.files.values().filter(|file| file.is_complete());
        let files = files.filter(|_| self.folder.is_none()).filter_map(|file| {
            Some(KeptFile {
                path: &file.place,
                time: file
                    .time
                    .saturating_add_signed(self.offset.saturating_neg()),
                bytes: file.bytes.as_deref()?,
            })
        });
        files.collect()
    }

    /// Puts files onto an empty stick that has no folder. They are as little trusted as those
    /// of a folder: what has no proper name is left out. `offset` as for `attach`.
    pub fn take_in(&mut self, files: &[KeptFile<'_>], offset: i64) -> Result<(), String> {
        let size: u64 = files.iter().map(|file| file.bytes.len() as u64).sum();
        if size > MOST_BYTES as u64 {
            return Err(TOO_MUCH.to_owned());
        }
        self.offset = offset;
        for file in files {
            self.take_in_one(file)?;
        }
        self.count_changes();
        self.version = 0;
        Ok(())
    }

    fn take_in_one(&mut self, file: &KeptFile<'_>) -> Result<(), String> {
        let time = file.time.saturating_add_signed(self.offset);
        let parts = file.path.split('/').map(|part| escape(&unescape(part)));
        let parts: Vec<String> = parts.collect();
        let name = parts.join("/");
        let is_ours = parts.iter().all(|part| is_name(part)) && is_path(&name);
        let parents = 1..parts.len();
        let is_in_file = parents.clone().any(|n| self.is_file(&parts[..n].join("/")));
        let is_free = !is_in_file && !self.files.contains_key(&key(&name));
        if !is_ours || !is_free {
            return Ok(());
        }
        if self.files.len() + MOST_PARTS > MOST_FILES {
            return Err(TOO_MUCH.to_owned());
        }
        // They keep the way that they are written in outside.
        let places: Vec<&str> = file.path.split('/').collect();
        for n in parents {
            let parent = parts[..n].join("/");
            if !self.is_directory(&parent) {
                self.insert(&parent, true, time).place = places[..n].join("/");
            }
        }
        let new = self.insert(&name, false, time);
        new.place = file.path.to_owned();
        new.size = file.bytes.len() as u32;
        new.bytes = Some(file.bytes.to_vec());
        new.is_there = true;
        Ok(())
    }
}

#[cfg(test)]
#[path = "stick_page_tests.rs"]
mod tests;
