//! A content file read in larger pieces than asked for. `read_to_end`, header probes and
//! disc sectors make many small reads, and in the browser each one is a call into
//! JavaScript and a synchronous read of a `File` slice.

use std::io::{self, Read, Seek, SeekFrom};

/// Smallest read passed on (larger requests go through as they are).
const READ_AHEAD: u64 = 64 * 1024;

/// Reads `size` bytes at `offset`; both lie inside the file.
pub trait ReadAt: Send {
    fn read_at(&mut self, offset: u64, size: usize) -> io::Result<Vec<u8>>;
}

/// An open file over a [`ReadAt`].
pub struct PagedFile<R> {
    reader: R,
    len: u64,
    pos: u64,
    /// Bytes read ahead, starting at `page_start`.
    page: Vec<u8>,
    page_start: u64,
}

impl<R: ReadAt> PagedFile<R> {
    pub fn new(reader: R, len: u64) -> Self {
        Self {
            reader,
            len,
            pos: 0,
            page: Vec::new(),
            page_start: 0,
        }
    }
}

impl<R: ReadAt> Read for PagedFile<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let rest = self.len.saturating_sub(self.pos);
        let want = (buf.len() as u64).min(rest);
        if want == 0 {
            return Ok(0);
        }
        // A read that crosses the end of the page starts a new one: some readers (the CHD
        // library) take the first answer for everything there is.
        let page_end = self.page_start + self.page.len() as u64;
        if self.pos < self.page_start || self.pos + want > page_end {
            let size = want.max(READ_AHEAD).min(rest) as usize;
            self.page = self.reader.read_at(self.pos, size)?;
            self.page_start = self.pos;
            if self.page.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
        let from = (self.pos - self.page_start) as usize;
        let got = (self.page.len() - from).min(want as usize);
        buf[..got].copy_from_slice(&self.page[from..from + got]);
        self.pos += got as u64;
        Ok(got)
    }
}

impl<R: ReadAt> Seek for PagedFile<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(pos) => Some(pos),
            SeekFrom::End(delta) => self.len.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
        };
        self.pos = target.ok_or_else(|| io::Error::other("seek before the start"))?;
        Ok(self.pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Counting(Vec<u8>, std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl ReadAt for Counting {
        fn read_at(&mut self, offset: u64, size: usize) -> io::Result<Vec<u8>> {
            self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(self.0[offset as usize..offset as usize + size].to_vec())
        }
    }

    #[test]
    fn small_reads_share_a_page_and_every_byte_arrives() {
        let bytes: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
        let reads = std::sync::Arc::default();
        let reader = Counting(bytes.clone(), std::sync::Arc::clone(&reads));
        let mut file = PagedFile::new(reader, bytes.len() as u64);
        let mut sector = [0; 2352];
        let mut seen = Vec::new();
        loop {
            match file.read(&mut sector).unwrap() {
                0 => break,
                got => seen.extend_from_slice(&sector[..got]),
            }
        }
        assert!(seen == bytes);
        assert_eq!(reads.load(std::sync::atomic::Ordering::Relaxed), 4);

        // Across the end of a page, too, all of it comes at once.
        file.seek(SeekFrom::Start(0)).unwrap();
        file.read_exact(&mut [0; 65_000]).unwrap();
        assert_eq!(file.read(&mut sector).unwrap(), sector.len());
        assert_eq!(sector[..], bytes[65_000..][..sector.len()]);

        assert_eq!(file.seek(SeekFrom::End(-3)).unwrap(), 199_997);
        assert_eq!(file.read(&mut sector).unwrap(), 3);
        assert_eq!(sector[..3], bytes[199_997..]);
        assert!(file.seek(SeekFrom::Start(1_000_000)).is_ok());
        assert_eq!(file.read(&mut sector).unwrap(), 0);
        assert!(file.seek(SeekFrom::End(-1_000_000)).is_err());
    }
}
