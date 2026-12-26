//! The disc of a game. Sectors are read when the program wants them; the disc is never in
//! memory as a whole.

use std::path::Path;

use disc_image::{open_data_track, DiscReader, SECTOR_DATA_BYTES};

pub const SECTOR: usize = SECTOR_DATA_BYTES;

/// A file or a directory, on the disc or the memory stick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub sector: u32,
    pub size: u32,
    pub is_directory: bool,
    /// The last change, in seconds since 1970, if it is on the memory stick.
    pub time: Option<u64>,
}

pub struct Disc {
    reader: Box<dyn DiscReader>,
}

/// Directories are larger than this only on damaged discs.
const MOST_SECTORS: u32 = 1024;

/// And so are programs: the memory has no room for more.
const LARGEST_PROGRAM: u32 = 64 << 20;

impl Disc {
    pub fn open(path: &Path) -> Result<Self, String> {
        let reader = open_data_track(path).map_err(|error| error.to_string())?;
        Ok(Self { reader })
    }

    pub fn sectors(&self) -> u32 {
        self.reader.sector_count().min(u32::MAX.into()) as u32
    }

    /// The caller knows that there is room for so much.
    pub fn read(&mut self, sector: u32, skip: usize, size: usize) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::with_capacity(size);
        let (mut sector, mut skip) = (sector.saturating_add((skip / SECTOR) as u32), skip % SECTOR);
        while bytes.len() < size {
            let data = self.reader.read_user_data(sector);
            let data = data.map_err(|error| error.to_string())?;
            let count = (size - bytes.len()).min(SECTOR - skip);
            bytes.extend_from_slice(&data[skip..skip + count]);
            skip = 0;
            sector = sector.saturating_add(1);
        }
        Ok(bytes)
    }

    /// What is in a directory, without itself and the one above.
    pub fn list(&mut self, sector: u32, size: u32) -> Vec<Entry> {
        let mut entries = Vec::new();
        for i in 0..size.div_ceil(SECTOR as u32).min(MOST_SECTORS) {
            let Ok(data) = self.reader.read_user_data(sector.saturating_add(i)) else {
                break;
            };
            let mut at = 0;
            while at + 33 < SECTOR && data[at] >= 34 {
                let end = (at + usize::from(data[at])).min(SECTOR);
                let record = &data[at..end];
                let word = |at: usize| {
                    u32::from_le_bytes([record[at], record[at + 1], record[at + 2], record[at + 3]])
                };
                let name = record.get(33..33 + usize::from(record[32])).unwrap_or(&[]);
                if name.len() > 1 || name.first().is_some_and(|&byte| byte > 1) {
                    let name = String::from_utf8_lossy(name);
                    entries.push(Entry {
                        name: name.split(';').next().unwrap_or("").to_owned(),
                        sector: word(2),
                        size: word(10),
                        is_directory: record[25] & 2 != 0,
                        time: None,
                    });
                }
                at = end;
            }
        }
        entries
    }

    fn root(&mut self) -> Option<Entry> {
        let head = self.reader.read_user_data(16).ok()?;
        let word =
            |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        (&head[1..6] == b"CD001").then(|| Entry {
            name: String::new(),
            sector: word(158),
            size: word(166),
            is_directory: true,
            time: None,
        })
    }

    pub fn find(&mut self, parts: &[String]) -> Option<Entry> {
        let mut entry = self.root()?;
        for part in parts {
            if !entry.is_directory {
                return None;
            }
            let list = self.list(entry.sector, entry.size);
            entry = list
                .into_iter()
                .find(|entry| entry.name.eq_ignore_ascii_case(part))?;
        }
        Some(entry)
    }

    /// A whole program.
    pub fn program(&mut self, path: &str) -> Option<Vec<u8>> {
        let parts: Vec<String> = path.split('/').map(str::to_owned).collect();
        let entry = self.find(&parts)?;
        if entry.is_directory || entry.size > LARGEST_PROGRAM {
            return None;
        }
        self.read(entry.sector, 0, entry.size as usize).ok()
    }
}

#[cfg(test)]
#[path = "disc_tests.rs"]
mod tests;
