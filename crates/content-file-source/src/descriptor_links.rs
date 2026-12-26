//! Files that only an open descriptor leads to. Android gives apps the files of a picked
//! folder that way, and may refuse to open them again by a path, `/proc/self/fd/N` included.
//! A symbolic link stands for such a file, under the name that a sheet has for it; its
//! target is that path, read here only for the number. Because the link is on disk, a core
//! in a library of its own finds the file, too.

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, RawFd};
use std::os::unix::fs::FileExt;
use std::path::Path;

use crate::{ContentFile, PagedFile, ReadAt};

const DESCRIPTORS: &str = "/proc/self/fd";

/// Makes `link` stand for the open `file`, which has to stay open as long as anything may
/// open the link.
pub fn link_to_descriptor(file: &File, link: &Path) -> io::Result<()> {
    let target = Path::new(DESCRIPTORS).join(file.as_raw_fd().to_string());
    std::os::unix::fs::symlink(target, link)
}

/// The open file that the link at `path` stands for, with a descriptor of its own. `None`:
/// no such link.
pub(crate) fn linked_file(path: &Path) -> Option<io::Result<File>> {
    let target = std::fs::read_link(path).ok()?;
    let number = target.strip_prefix(DESCRIPTORS).ok()?.to_str()?;
    let number: RawFd = number.parse().ok().filter(|number| *number >= 0)?;
    // SAFETY: only borrowed for the call that copies it. A number that is not open is an
    // error of that call; `link_to_descriptor` asks to keep it open.
    #[allow(unsafe_code)]
    let descriptor = unsafe { BorrowedFd::borrow_raw(number) };
    Some(descriptor.try_clone_to_owned().map(File::from))
}

/// Reads at offsets of its own: copies of a descriptor share one position.
pub(crate) fn reader(file: File) -> io::Result<ContentFile> {
    let len = file.metadata()?.len();
    Ok(Box::new(PagedFile::new(Offsets(file), len)))
}

struct Offsets(File);

impl ReadAt for Offsets {
    fn read_at(&mut self, offset: u64, size: usize) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; size];
        self.0.read_exact_at(&mut bytes, offset)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Seek, SeekFrom};

    use super::*;

    #[test]
    fn a_link_to_a_descriptor_reads_the_open_file() {
        let folder = tempfile::tempdir().unwrap();
        let original = folder.path().join("disc");
        let bytes: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(&original, &bytes).unwrap();
        let file = File::open(&original).unwrap();
        // Nothing but the descriptor leads there from now on.
        std::fs::remove_file(&original).unwrap();
        let link = folder.path().join("Track 3.bin");
        link_to_descriptor(&file, &link).unwrap();

        assert!(crate::is_file(&link));
        assert_eq!(crate::len(&link).unwrap(), 200_000);
        // Two readers, turn by turn.
        let mut readers = [150_000, 0].map(|start| {
            let mut reader = crate::open(&link).unwrap();
            reader.seek(SeekFrom::Start(start)).unwrap();
            (reader, start as usize)
        });
        for _ in 0..10 {
            for (reader, at) in &mut readers {
                let mut sector = [0; 2352];
                reader.read_exact(&mut sector).unwrap();
                assert!(sector[..] == bytes[*at..*at + 2352]);
                *at += 2352;
            }
        }
        // The readers have descriptors of their own.
        drop(file);
        assert!(readers[0].0.read_exact(&mut [0; 1000]).is_ok());
    }

    #[test]
    fn other_links_and_closed_files() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        std::fs::write(&file, b"abc").unwrap();
        let link = folder.path().join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(linked_file(&file).is_none() && linked_file(&link).is_none());
        assert_eq!(crate::len(&link).unwrap(), 3);

        // Far above any number in use.
        let closed = folder.path().join("closed");
        std::os::unix::fs::symlink("/proc/self/fd/1000000", &closed).unwrap();
        assert!(!crate::is_file(&closed));
        assert!(crate::open(&closed).is_err() && crate::len(&closed).is_err());
    }
}
