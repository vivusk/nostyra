//! Files that programs on the machine make, for a frontend without a save directory: a web
//! page keeps all of them and hands them back at the next start.

/// One of them, as it was when it was last complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeptFile<'a> {
    /// Relative to the save directory, with `/`.
    pub path: &'a str,
    /// The last change, in seconds since 1970, UTC.
    pub time: u64,
    pub bytes: &'a [u8],
}

/// For each file the lengths of its path and of its bytes (32 bits), its time (64 bits), then
/// both. All numbers are little-endian.
const HEAD: usize = 16;

impl<'a> KeptFile<'a> {
    pub(crate) fn pack(files: &[Self], to: &mut Vec<u8>) {
        let sizes = files.iter().map(|file| file.path.len() + file.bytes.len());
        to.clear();
        to.reserve_exact(sizes.map(|size| HEAD + size).sum());
        for file in files {
            for length in [file.path.len(), file.bytes.len()] {
                to.extend((length as u32).to_le_bytes());
            }
            to.extend(file.time.to_le_bytes());
            to.extend(file.path.as_bytes());
            to.extend(file.bytes);
        }
    }

    /// `None` if this is not what [`pack`](Self::pack) writes.
    pub(crate) fn unpack(mut packed: &'a [u8]) -> Option<Vec<Self>> {
        let mut files = Vec::new();
        while !packed.is_empty() {
            let (path_length, rest) = packed.split_first_chunk()?;
            let (length, rest) = rest.split_first_chunk()?;
            let (time, rest) = rest.split_first_chunk()?;
            let (path, rest) = rest.split_at_checked(u32::from_le_bytes(*path_length) as usize)?;
            let (bytes, rest) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
            files.push(Self {
                path: std::str::from_utf8(path).ok()?,
                time: u64::from_le_bytes(*time),
                bytes,
            });
            packed = rest;
        }
        Some(files)
    }
}
