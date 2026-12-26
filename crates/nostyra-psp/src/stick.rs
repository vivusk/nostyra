//! The memory stick. For now it is only in memory and forgotten at the end.

use std::collections::BTreeMap;

use crate::disc::Entry;

#[derive(Default)]
pub struct Stick {
    /// Files by their whole path. Directories have no bytes, but a name with a slash at its
    /// end.
    files: BTreeMap<String, Vec<u8>>,
    /// Names by number, for open files.
    names: Vec<String>,
}

impl Stick {
    fn number(&mut self, name: &str) -> u32 {
        let known = self.names.iter().position(|known| known == name);
        known.unwrap_or_else(|| {
            self.names.push(name.to_owned());
            self.names.len() - 1
        }) as u32
    }

    pub fn open(&mut self, name: &str, creates: bool, clears: bool) -> Option<u32> {
        if creates {
            self.files.entry(name.to_owned()).or_default();
        }
        let file = self.files.get_mut(name)?;
        if clears {
            file.clear();
        }
        Some(self.number(name))
    }

    fn file(&mut self, number: u32) -> Option<&mut Vec<u8>> {
        self.files.get_mut(self.names.get(number as usize)?)
    }

    pub fn size(&mut self, number: u32) -> u32 {
        self.file(number).map_or(0, |file| file.len() as u32)
    }

    pub fn read(&mut self, number: u32, at: u32, size: u32) -> Vec<u8> {
        let Some(file) = self.file(number) else {
            return Vec::new();
        };
        let start = (at as usize).min(file.len());
        file[start..(start + size as usize).min(file.len())].to_vec()
    }

    pub fn write(&mut self, number: u32, at: u32, bytes: &[u8]) {
        let end = at as usize + bytes.len();
        // More than any memory stick of the time.
        if end > 64 << 20 {
            return;
        }
        if let Some(file) = self.file(number) {
            if file.len() < end {
                file.resize(end, 0);
            }
            file[at as usize..end].copy_from_slice(bytes);
        }
    }

    pub fn make_directory(&mut self, name: &str) {
        self.files.entry(format!("{name}/")).or_default();
    }

    pub fn remove(&mut self, name: &str) -> bool {
        self.files.remove(name).is_some()
    }

    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        let file = self.files.remove(from);
        let is_there = file.is_some();
        self.files.extend(file.map(|file| (to.to_owned(), file)));
        is_there
    }

    pub fn look(&mut self, name: &str) -> Option<Entry> {
        let sector = self.number(name);
        let directory = format!("{name}/");
        if let Some(file) = self.files.get(name) {
            return Some(Entry {
                name: name.to_owned(),
                sector,
                size: file.len() as u32,
                is_directory: false,
            });
        }
        let is_there = name.is_empty() || self.files.keys().any(|key| key.starts_with(&directory));
        is_there.then(|| Entry {
            name: name.to_owned(),
            sector,
            size: 0,
            is_directory: true,
        })
    }

    pub fn list(&mut self, number: u32) -> Vec<Entry> {
        let Some(name) = self.names.get(number as usize) else {
            return Vec::new();
        };
        let start = if name.is_empty() {
            String::new()
        } else {
            format!("{name}/")
        };
        let mut entries: Vec<Entry> = Vec::new();
        for (path, bytes) in &self.files {
            let Some(rest) = path.strip_prefix(&start).filter(|rest| !rest.is_empty()) else {
                continue;
            };
            let (name, is_directory) = match rest.split_once('/') {
                Some((name, _)) => (name, true),
                None => (rest, false),
            };
            if entries.last().is_none_or(|last| last.name != name) {
                entries.push(Entry {
                    name: name.to_owned(),
                    sector: 0,
                    size: if is_directory { 0 } else { bytes.len() as u32 },
                    is_directory,
                });
            }
        }
        entries
    }
}
