//! Opens `.chd` files. The `chd` crate allocates as much as the header asks for and follows
//! the chain of metadata wherever it leads, so a damaged file could take gigabytes of memory
//! or never end. What no disc has is refused here first.

use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use chd::Chd;
use content_file_source::ContentFile;

use crate::DiscError;

/// The largest disc, a DVD with two layers, in hunks of one sector.
const MAX_HUNKS: u64 = 1 << 22;
/// Before the crate makes room for one.
const MAX_HUNK_BYTES: u64 = 16 << 20;
/// A CD has at most 99 tracks, with a line of text each.
const MAX_METADATA: usize = 1000;
const MAX_METADATA_BYTES: u64 = 1 << 20;

const DAMAGED: DiscError = DiscError::Format("CHD file is damaged");

pub(crate) fn open_chd_file(path: &Path) -> Result<Chd<BufReader<ContentFile>>, DiscError> {
    let mut file = BufReader::new(content_file_source::open(path)?);
    check(&mut file)?;
    file.seek(SeekFrom::Start(0))?;
    Ok(Chd::open(file, None)?)
}

/// `N` bytes at `at` as a big-endian number.
fn number<const N: usize>(file: &mut (impl Read + Seek), at: u64) -> Result<u64, DiscError> {
    let mut bytes = [0; N];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut bytes).map_err(|_| DAMAGED)?;
    Ok(bytes
        .iter()
        .fold(0, |number, &byte| number << 8 | u64::from(byte)))
}

fn check(file: &mut (impl Read + Seek)) -> Result<(), DiscError> {
    let mut magic = [0; 8];
    file.read_exact(&mut magic).map_err(|_| DAMAGED)?;
    if &magic != b"MComprHD" {
        return Err(DiscError::Format("not a CHD file"));
    }
    let metadata = match number::<4>(file, 12)? {
        3 | 4 => number::<8>(file, 36)?,
        5 => {
            check_map(file)?;
            number::<8>(file, 48)?
        }
        // The older ones have no metadata, and for others the crate has an error.
        _ => 0,
    };
    check_metadata(file, metadata)
}

/// Version 5: the table of the hunks.
fn check_map(file: &mut (impl Read + Seek)) -> Result<(), DiscError> {
    let compression = number::<4>(file, 16)?;
    let logical_bytes = number::<8>(file, 32)?;
    let map = number::<8>(file, 40)?;
    let hunk_bytes = number::<4>(file, 56)?;
    if hunk_bytes == 0
        || hunk_bytes > MAX_HUNK_BYTES
        || logical_bytes.div_ceil(hunk_bytes) > MAX_HUNKS
    {
        return Err(DAMAGED);
    }
    // A packed table begins with its size.
    if compression != 0 && number::<4>(file, map)? > file.seek(SeekFrom::End(0))? {
        return Err(DAMAGED);
    }
    Ok(())
}

fn check_metadata(file: &mut (impl Read + Seek), first: u64) -> Result<(), DiscError> {
    let (mut at, mut bytes) = (first, 0);
    for _ in 0..MAX_METADATA {
        if at == 0 {
            return Ok(());
        }
        // Behind the tag, one byte of flags and the size.
        bytes += number::<3>(file, at.checked_add(5).ok_or(DAMAGED)?)?;
        if bytes > MAX_METADATA_BYTES {
            break;
        }
        at = number::<8>(file, at.checked_add(8).ok_or(DAMAGED)?)?;
    }
    Err(DAMAGED)
}

#[cfg(test)]
#[path = "chd_file_tests.rs"]
mod tests;
