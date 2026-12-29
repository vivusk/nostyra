//! The part of `std::fs` that is needed here, answered by the page's worker.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::host::{ask, ask_bytes, Op};

/// Files go over in pieces of this size: each call costs a turn of the worker.
const PIECE: usize = 1024 * 1024;
const FILE: u8 = 1;

/// A new file is there, or replaces the old one, only with [`File::sync_all`].
pub const NEW_FILES_APPEAR_WHOLE: bool = true;

fn text(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| io::ErrorKind::InvalidInput.into())
}

fn simple(op: Op, path: &Path) -> io::Result<()> {
    ask(op, text(path)?, &[], 0).map(|_| ())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileType(u8);

impl FileType {
    pub fn is_file(&self) -> bool {
        self.0 == FILE
    }

    pub fn is_dir(&self) -> bool {
        self.0 != FILE
    }
}

#[derive(Debug, Clone)]
pub struct Metadata {
    kind: FileType,
    len: u64,
    modified_ms: u64,
}

impl Metadata {
    pub fn is_file(&self) -> bool {
        self.kind.is_file()
    }

    pub fn is_dir(&self) -> bool {
        self.kind.is_dir()
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// When the browser gives none, a folder's for example, the start of 1970.
    pub fn modified(&self) -> io::Result<SystemTime> {
        Ok(UNIX_EPOCH + Duration::from_millis(self.modified_ms))
    }
}

pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    let bytes = ask_bytes(Op::Stat, text(path.as_ref())?, &[], 0)?;
    let number = |at: usize| -> io::Result<u64> {
        let bytes = bytes.get(at..at + 8).ok_or(io::ErrorKind::InvalidData)?;
        let bytes: [u8; 8] = bytes.try_into().map_err(io::Error::other)?;
        Ok(f64::from_le_bytes(bytes) as u64)
    };
    Ok(Metadata {
        len: number(0)?,
        modified_ms: number(8)?,
        kind: FileType(*bytes.get(16).ok_or(io::ErrorKind::InvalidData)?),
    })
}

/// Browsers show no symbolic links.
pub fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    metadata(path)
}

pub fn is_file(path: &Path) -> bool {
    metadata(path).is_ok_and(|meta| meta.is_file())
}

pub fn is_dir(path: &Path) -> bool {
    metadata(path).is_ok_and(|meta| meta.is_dir())
}

pub fn exists(path: &Path) -> bool {
    metadata(path).is_ok()
}

/// Paths are the worker's own and have one spelling each.
pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    metadata(path.as_ref())?;
    Ok(path.as_ref().to_path_buf())
}

#[derive(Debug, Clone)]
pub struct DirEntry {
    path: PathBuf,
    kind: FileType,
}

impl DirEntry {
    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }

    pub fn file_name(&self) -> OsString {
        self.path.file_name().unwrap_or_default().to_os_string()
    }

    pub fn file_type(&self) -> io::Result<FileType> {
        Ok(self.kind)
    }

    pub fn metadata(&self) -> io::Result<Metadata> {
        metadata(&self.path)
    }
}

/// The entries, read at once.
pub type ReadDir = std::vec::IntoIter<io::Result<DirEntry>>;

pub fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
    let path = path.as_ref();
    let bytes = ask_bytes(Op::List, text(path)?, &[], 0)?;
    let entries = bytes.split(|byte| *byte == 0);
    let entries = entries.filter_map(|entry| entry.split_first());
    let entries = entries.map(|(kind, name)| {
        let name = std::str::from_utf8(name).map_err(io::Error::other)?;
        Ok(DirEntry {
            path: path.join(name),
            kind: FileType(*kind),
        })
    });
    Ok(entries.collect::<Vec<_>>().into_iter())
}

pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    simple(Op::CreateDirs, path.as_ref())
}

pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    simple(Op::RemoveFile, path.as_ref())
}

pub fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    simple(Op::RemoveDir, path.as_ref())
}

pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let (from, to) = (text(from.as_ref())?, text(to.as_ref())?);
    ask(Op::Rename, from, to.as_bytes(), 0).map(|_| ())
}

/// Browsers have none: callers copy instead.
pub fn hard_link(_from: impl AsRef<Path>, _to: impl AsRef<Path>) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<u64> {
    let mut from = File::open(from)?;
    let mut to = File::create(to)?;
    let len = io::copy(&mut from, &mut to)?;
    to.sync_all()?;
    Ok(len)
}

pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Replaces the file at once: a reader sees the old or the new content.
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes.as_ref())?;
    file.sync_all()
}

#[derive(Debug)]
enum Mode {
    /// The next byte to ask the worker for.
    Read {
        at: u64,
    },
    Write,
    /// Written completely.
    Closed,
}

/// A file read from the start, or a new one written to the end.
#[derive(Debug)]
pub struct File {
    id: u64,
    mode: Mode,
    /// Read: bytes from `taken` on are still to be handed out. Write: not yet sent.
    piece: Vec<u8>,
    taken: usize,
}

impl File {
    fn new(op: Op, path: &Path, mode: Mode) -> io::Result<Self> {
        Ok(Self {
            id: ask(op, text(path)?, &[], 0)?,
            mode,
            piece: Vec::new(),
            taken: 0,
        })
    }

    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::new(Op::OpenRead, path.as_ref(), Mode::Read { at: 0 })
    }

    /// The file appears, or is replaced, with [`Self::sync_all`].
    pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::new(Op::Create, path.as_ref(), Mode::Write)
    }

    fn send(&mut self) -> io::Result<()> {
        if !self.piece.is_empty() {
            ask(Op::Append, "", &self.piece, self.id)?;
            self.piece.clear();
        }
        Ok(())
    }

    /// Puts the file in its place. Nothing can be written after it.
    pub fn sync_all(&mut self) -> io::Result<()> {
        if matches!(self.mode, Mode::Write) {
            self.send()?;
            ask(Op::Commit, "", &[], self.id)?;
            self.mode = Mode::Closed;
        }
        Ok(())
    }
}

impl Read for File {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let Mode::Read { at } = &mut self.mode else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        if self.taken == self.piece.len() {
            // The number holds both: a file has far fewer pieces than 2^32.
            let which = (*at / PIECE as u64) << 32 | self.id;
            self.piece = ask_bytes(Op::ReadAt, "", &[], which)?;
            self.taken = 0;
            *at += PIECE as u64;
        }
        let left = &self.piece[self.taken..];
        let len = left.len().min(out.len());
        out[..len].copy_from_slice(&left[..len]);
        self.taken += len;
        Ok(len)
    }
}

impl Write for File {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !matches!(self.mode, Mode::Write) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.piece.extend_from_slice(bytes);
        if self.piece.len() >= PIECE {
            self.send()?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.send()
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let op = match self.mode {
            Mode::Read { .. } => Op::CloseRead,
            Mode::Write => Op::Discard,
            Mode::Closed => return,
        };
        let _ = ask(op, "", &[], self.id); // nothing to do about it here
    }
}
