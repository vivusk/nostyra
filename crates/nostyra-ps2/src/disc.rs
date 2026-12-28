//! The files of a disc.

use disc_image::disc_sector_reader::{open_data_track, DiscReader};
use disc_image::is_m3u_ext;
use disc_image::m3u_playlist::playlist_entries;
use std::collections::BTreeMap;
use std::path::Path;

pub const SECTOR: usize = 2048;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct File {
    pub sector: u32,
    pub size: u32,
    pub folder: bool,
    /// Year since 1900, month, day, hour, minute, second.
    pub date: [u8; 6],
}

kept!(File {
    sector,
    size,
    folder,
    date
});

pub struct Disc {
    reader: Box<dyn DiscReader>,
    /// By path in capitals with `/` between, without a version.
    files: BTreeMap<String, File>,
    pub sectors: u32,
}

/// How a path is written in `files`.
fn plain(path: &str) -> String {
    let path = path.split_once(':').map_or(path, |(_, path)| path);
    let path = path.split(';').next().unwrap_or(path);
    path.replace('\\', "/").trim_matches('/').to_uppercase()
}

impl Disc {
    /// Of a playlist the first disc.
    pub fn open(path: &Path) -> Result<Self, String> {
        let extension = path.extension().and_then(|e| e.to_str());
        let reader = if extension.is_some_and(is_m3u_ext) {
            // There is always one.
            playlist_entries(path).and_then(|discs| open_data_track(&discs[0]))
        } else {
            open_data_track(path)
        };
        Self::with_reader(reader.map_err(|e| e.to_string())?)
    }

    pub fn with_reader(reader: Box<dyn DiscReader>) -> Result<Self, String> {
        let mut disc = Self {
            reader,
            files: BTreeMap::new(),
            sectors: 0,
        };
        let volume = disc.sector(16);
        if &volume[1..6] != b"CD001" {
            return Err("no file system on the disc".into());
        }
        disc.sectors = long(&volume[80..]);
        let (sector, size) = (long(&volume[158..]), long(&volume[166..]));
        disc.folder("", sector, size, 0);
        Ok(disc)
    }

    /// Reads a folder and those in it.
    fn folder(&mut self, name: &str, sector: u32, size: u32, depth: u32) {
        // Broken discs may have folders in a circle, or endless ones.
        if depth > 8 || size > 1 << 20 {
            return;
        }
        for i in 0..size.div_ceil(SECTOR as u32) {
            let data = self.sector(sector + i);
            let mut at = 0;
            while at + 34 <= SECTOR && data[at] >= 34 {
                let entry = &data[at..(at + data[at] as usize).min(SECTOR)];
                at += data[at] as usize;
                let length = entry[32] as usize;
                let Some(text) = entry.get(33..33 + length) else {
                    break;
                };
                if matches!(text, [0 | 1]) || self.files.len() > 100_000 {
                    continue;
                }
                let text = plain(&String::from_utf8_lossy(text));
                let path = if name.is_empty() {
                    text
                } else {
                    format!("{name}/{text}")
                };
                let file = File {
                    sector: long(&entry[2..]),
                    size: long(&entry[10..]),
                    folder: entry[25] & 2 != 0,
                    date: std::array::from_fn(|i| entry[18 + i]),
                };
                self.files.insert(path.clone(), file);
                if file.folder {
                    self.folder(&path, file.sector, file.size, depth + 1);
                }
            }
        }
    }

    pub fn find(&self, path: &str) -> Option<File> {
        self.files.get(&plain(path)).copied()
    }

    pub fn files(&self) -> impl Iterator<Item = (&String, &File)> {
        self.files.iter()
    }

    /// The 2048 bytes of a sector; zeros where there is nothing.
    pub fn sector(&mut self, number: u32) -> [u8; SECTOR] {
        self.reader.read_user_data(number).unwrap_or([0; SECTOR])
    }

    pub fn read(&mut self, file: File) -> Vec<u8> {
        let size = file.size.min(64 << 20);
        let mut data = Vec::with_capacity(size as usize + SECTOR);
        for i in 0..size.div_ceil(SECTOR as u32) {
            data.extend_from_slice(&self.sector(file.sector + i));
        }
        data.truncate(size as usize);
        data
    }

    /// The program that the disc starts with, as SYSTEM.CNF names it.
    pub fn boot_path(&mut self) -> Option<String> {
        let file = self.find("SYSTEM.CNF")?;
        let text = self.read(file);
        let text = String::from_utf8_lossy(&text);
        text.lines().find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name.trim().eq_ignore_ascii_case("BOOT2")).then(|| value.trim().to_string())
        })
    }
}

fn long(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

#[cfg(test)]
mod tests {
    use super::*;
    use content_file_source::{with_source, ContentFile, ContentFileSource};
    use std::io;
    use std::rc::Rc;

    const FILES: [(&str, &[u8]); 2] = [
        ("Game.m3u", b"# two discs\none.iso\ntwo.iso\n"),
        (
            "one.iso",
            include_bytes!("../../../test-assets/roms/nostyra-test-ps2.iso"),
        ),
    ];

    struct Folder;

    impl Folder {
        fn file(path: &Path) -> io::Result<&'static [u8]> {
            let found = FILES.iter().find(|(name, _)| path == Path::new(name));
            found
                .map(|(_, data)| *data)
                .ok_or_else(|| io::ErrorKind::NotFound.into())
        }
    }

    impl ContentFileSource for Folder {
        fn open(&self, path: &Path) -> io::Result<ContentFile> {
            Ok(Box::new(io::Cursor::new(Self::file(path)?)))
        }

        fn len(&self, path: &Path) -> io::Result<u64> {
            Ok(Self::file(path)?.len() as u64)
        }

        fn is_file(&self, path: &Path) -> bool {
            Self::file(path).is_ok()
        }
    }

    #[test]
    fn a_playlist_opens_its_first_disc() {
        with_source(Rc::new(Folder), || {
            let mut disc = Disc::open(Path::new("Game.m3u")).expect("the first disc");
            assert!(disc.boot_path().is_some());
            assert!(Disc::open(Path::new("two.iso")).is_err());
        });
    }
}
