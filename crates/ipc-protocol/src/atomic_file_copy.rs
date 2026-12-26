//! Copies a small save file so that the copy is either whole or not there.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

/// Copies `from` to `to` (replaced if it exists) through a temporary file. The copy
/// keeps the time of `from`: which save is newer is decided by file times, also after
/// somebody puts a copy back.
pub(crate) fn copy_atomically(from: &Path, to: &Path) -> io::Result<()> {
    let mut tmp = to.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = Path::new(&tmp);
    let copied = copy_then_rename(from, tmp, to);
    if copied.is_err() {
        let _ = fs::remove_file(tmp); // best effort: no stray temp file
    }
    copied.map_err(|err| {
        let (from, to) = (from.display(), to.display());
        io::Error::new(err.kind(), format!("cannot copy {from} to {to}: {err}"))
    })
}

fn copy_then_rename(from: &Path, tmp: &Path, to: &Path) -> io::Result<()> {
    copy_to_disk(from, tmp)?;
    fs::rename(tmp, to)
}

/// Copies `from` over `to`, with its time, and waits until the bytes are on the disk.
pub(crate) fn copy_to_disk(from: &Path, to: &Path) -> io::Result<()> {
    let bytes = fs::read(from)?;
    let mut file = File::create(to)?;
    file.write_all(&bytes)?;
    if let Ok(modified) = fs::metadata(from).and_then(|meta| meta.modified()) {
        let _ = file.set_modified(modified); // the bytes matter more than the time
    }
    file.sync_all()
}
