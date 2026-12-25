//! The files of a disc game in the browser: the page keeps them, the core reads pieces.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use content_file_source::{lookup_key, ContentFile, ContentFileSource, PagedFile, ReadAt};

/// Fills the slice with the bytes at an offset of the page's file with this number; false
/// if that failed.
pub type ReadPageFile = fn(u32, u64, &mut [u8]) -> bool;

struct Entry {
    path: PathBuf,
    key: String,
    number: u32,
    len: u64,
}

/// What the page has offered so far. Cheap to clone.
#[derive(Clone)]
pub struct PageFiles {
    read: ReadPageFile,
    entries: Arc<Vec<Entry>>,
}

impl PageFiles {
    pub fn new(read: ReadPageFile) -> Self {
        Self {
            read,
            entries: Arc::default(),
        }
    }

    /// Not while a game runs: its open files keep what they have.
    pub fn add(&mut self, path: &str, number: u32, len: u64) {
        if let Some(entries) = Arc::get_mut(&mut self.entries) {
            entries.push(Entry {
                path: path.into(),
                key: lookup_key(Path::new(path)),
                number,
                len,
            });
        }
    }

    fn entry(&self, path: &Path) -> Option<&Entry> {
        let key = lookup_key(path);
        self.entries.iter().find(|entry| entry.key == key)
    }

    fn existing(&self, path: &Path) -> io::Result<&Entry> {
        self.entry(path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path.display().to_string()))
    }
}

impl ContentFileSource for PageFiles {
    fn open(&self, path: &Path) -> io::Result<ContentFile> {
        let entry = self.existing(path)?;
        let reader = PageReader {
            read: self.read,
            number: entry.number,
        };
        Ok(Box::new(PagedFile::new(reader, entry.len)))
    }

    fn len(&self, path: &Path) -> io::Result<u64> {
        self.existing(path).map(|entry| entry.len)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.entry(path).is_some()
    }

    fn canonical(&self, path: &Path) -> PathBuf {
        self.entry(path)
            .map_or_else(|| lookup_key(path).into(), |entry| entry.path.clone())
    }
}

struct PageReader {
    read: ReadPageFile,
    number: u32,
}

impl ReadAt for PageReader {
    fn read_at(&mut self, offset: u64, size: usize) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; size];
        if (self.read)(self.number, offset, &mut bytes) {
            Ok(bytes)
        } else {
            Err(io::Error::other("the page could not read the file"))
        }
    }
}
