use crate::content_hash::to_hex;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::time::Instant;
const COPY_BUFFER_BYTES: usize = 1024 * 1024;

pub(super) fn check_deadline(deadline: Option<Instant>) -> io::Result<()> {
    if deadline.is_some_and(|end| Instant::now() >= end) {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(())
}

/// Copies `reader` into `out` in 1 MiB chunks; sha256 of the bytes copied.
pub(super) fn copy_hashed(
    reader: &mut dyn Read,
    out: &mut dyn Write,
    deadline: Option<Instant>,
) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; COPY_BUFFER_BYTES];
    loop {
        check_deadline(deadline)?;
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read])?;
    }
    Ok(to_hex(&hasher.finalize()))
}
