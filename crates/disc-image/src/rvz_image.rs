//! GameCube discs in `.rvz` files: any bytes of the disc, unpacked piece by piece.
//!
//! Written from the format description `docs/WiaAndRvz.md` of the Dolphin project. All
//! numbers are big-endian. The disc is cut into chunks; each is stored plain or as a
//! zstandard frame, and may be "packed": runs of the padding that Nintendo's tools made
//! with a pseudorandom generator are kept as the generator's seed.
//!
//! Not read yet: the encrypted partitions of Wii discs, and other compression methods.

use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use content_file_source::ContentFile;

use crate::DiscError;

const HEAD_BYTES: usize = 0x48;
const DISC_BYTES: usize = 0xDC;
const RAW_ENTRY_BYTES: usize = 24;
const GROUP_ENTRY_BYTES: usize = 12;
const SECTOR_BYTES: u64 = 0x8000;
const ZSTANDARD: u32 = 5;
const NOT_COMPRESSED: u32 = 0;
const MAX_CHUNK_BYTES: u32 = 32 * 1024 * 1024;
const MAX_GROUPS: u32 = 4 * 1024 * 1024;
/// Chunks kept unpacked.
const KEPT_CHUNKS: usize = 16;
const TOP_BIT: u32 = 0x8000_0000;

const DAMAGED: DiscError = DiscError::Format("damaged RVZ image");

#[derive(Clone, Copy)]
struct Group {
    offset: u64,
    bytes: u32,
    compressed: bool,
    packed_bytes: u32,
}

#[derive(Clone, Copy)]
struct RawArea {
    start: u64,
    bytes: u64,
    first_group: u32,
    groups: u32,
}

/// A disc in an RVZ file.
pub struct RvzReader {
    file: BufReader<ContentFile>,
    disc_bytes: u64,
    chunk_bytes: u64,
    areas: Vec<RawArea>,
    groups: Vec<Group>,
    head: [u8; 0x80],
    /// The most recently used comes last.
    kept: Vec<(u32, Vec<u8>)>,
}

fn be32(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u32::from_be_bytes)
}

fn be64(bytes: &[u8], at: usize) -> u64 {
    u64::from(be32(bytes, at)) << 32 | u64::from(be32(bytes, at + 4))
}

impl RvzReader {
    pub fn open(path: &Path) -> Result<Self, DiscError> {
        let mut file = BufReader::new(content_file_source::open(path)?);
        let mut start = [0u8; HEAD_BYTES + DISC_BYTES];
        file.read_exact(&mut start).map_err(|_| DAMAGED)?;
        if &start[..4] != b"RVZ\x01" {
            return Err(DiscError::Format("not an RVZ image"));
        }
        let disc = &start[HEAD_BYTES..];
        let compression = be32(disc, 4);
        if compression != ZSTANDARD && compression != NOT_COMPRESSED {
            return Err(DiscError::Format(
                "this RVZ image uses a compression that is not supported",
            ));
        }
        if be32(disc, 0x90) != 0 {
            return Err(DiscError::Format("Wii RVZ images are not supported"));
        }
        let chunk_bytes = be32(disc, 0x0C);
        let (raw_count, group_count) = (be32(disc, 0xB4), be32(disc, 0xC4));
        if !(SECTOR_BYTES as u32..=MAX_CHUNK_BYTES).contains(&chunk_bytes)
            || group_count > MAX_GROUPS
            || raw_count > group_count
        {
            return Err(DAMAGED);
        }
        let mut table = |offset: u64, stored: u32, bytes: usize| {
            let packed = read_at(&mut file, offset, stored)?;
            if compression == NOT_COMPRESSED {
                return Ok(packed);
            }
            unpack_frame(&packed, bytes)
        };
        let raw = table(
            be64(disc, 0xB8),
            be32(disc, 0xC0),
            raw_count as usize * RAW_ENTRY_BYTES,
        )?;
        let list = table(
            be64(disc, 0xC8),
            be32(disc, 0xD0),
            group_count as usize * GROUP_ENTRY_BYTES,
        )?;
        if raw.len() < raw_count as usize * RAW_ENTRY_BYTES
            || list.len() < group_count as usize * GROUP_ENTRY_BYTES
        {
            return Err(DAMAGED);
        }
        let areas = raw
            .as_chunks::<RAW_ENTRY_BYTES>()
            .0
            .iter()
            .take(raw_count as usize)
            .map(|entry| {
                let (at, bytes) = (be64(entry, 0), be64(entry, 8));
                let skipped = at % SECTOR_BYTES;
                RawArea {
                    start: at - skipped,
                    bytes: bytes.saturating_add(skipped),
                    first_group: be32(entry, 16),
                    groups: be32(entry, 20),
                }
            })
            .collect();
        let groups = list
            .as_chunks::<GROUP_ENTRY_BYTES>()
            .0
            .iter()
            .take(group_count as usize)
            .map(|entry| Group {
                offset: u64::from(be32(entry, 0)) * 4,
                bytes: be32(entry, 4) & !TOP_BIT,
                compressed: be32(entry, 4) & TOP_BIT != 0,
                packed_bytes: be32(entry, 8),
            })
            .collect();
        let mut head = [0; 0x80];
        head.copy_from_slice(&disc[0x10..0x90]);
        Ok(Self {
            disc_bytes: be64(&start, 0x24),
            chunk_bytes: u64::from(chunk_bytes),
            areas,
            groups,
            head,
            kept: Vec::new(),
            file,
        })
    }

    /// Length of the whole disc.
    pub fn disc_bytes(&self) -> u64 {
        self.disc_bytes
    }

    /// Fills `out` with the disc's bytes from `at` on. Past the end there are zeros.
    pub fn read(&mut self, at: u64, out: &mut [u8]) -> Result<(), DiscError> {
        let mut done = 0;
        while done < out.len() {
            let here = at.saturating_add(done as u64);
            let rest = &mut out[done..];
            let Some(area) = self
                .areas
                .iter()
                .find(|a| here >= a.start && here - a.start < a.bytes)
                .copied()
            else {
                let next = self.areas.iter().map(|a| a.start).filter(|&s| s > here);
                let gap = next.min().map_or(rest.len() as u64, |s| s - here);
                let count = gap.min(rest.len() as u64) as usize;
                rest[..count].fill(0);
                done += count;
                continue;
            };
            let inside = here - area.start;
            let index = inside / self.chunk_bytes;
            if index >= u64::from(area.groups) {
                return Err(DAMAGED);
            }
            let chunk_start = index * self.chunk_bytes;
            let chunk_bytes = (area.bytes - chunk_start).min(self.chunk_bytes) as usize;
            let group = area.first_group.checked_add(index as u32).ok_or(DAMAGED)?;
            let chunk = self.chunk(group, area.start + chunk_start, chunk_bytes)?;
            let from = (inside - chunk_start) as usize;
            let count = (chunk_bytes - from).min(rest.len());
            rest[..count].copy_from_slice(&chunk[from..from + count]);
            done += count;
        }
        if let Some(head) = usize::try_from(at).ok().and_then(|at| self.head.get(at..)) {
            let count = head.len().min(out.len());
            out[..count].copy_from_slice(&head[..count]);
        }
        Ok(())
    }

    fn chunk(&mut self, group: u32, at: u64, bytes: usize) -> Result<&[u8], DiscError> {
        if let Some(place) = self.kept.iter().position(|(kept, _)| *kept == group) {
            let last = self.kept.len() - 1;
            self.kept[place..=last].rotate_left(1);
        } else {
            let info = *self.groups.get(group as usize).ok_or(DAMAGED)?;
            let data = self.unpack(info, at, bytes)?;
            if self.kept.len() == KEPT_CHUNKS {
                self.kept.remove(0);
            }
            self.kept.push((group, data));
        }
        self.kept.last().map(|(_, data)| &data[..]).ok_or(DAMAGED)
    }

    fn unpack(&mut self, group: Group, at: u64, bytes: usize) -> Result<Vec<u8>, DiscError> {
        if group.bytes == 0 {
            return Ok(vec![0; bytes]);
        }
        if group.bytes > 2 * MAX_CHUNK_BYTES || group.packed_bytes > 2 * MAX_CHUNK_BYTES {
            return Err(DAMAGED);
        }
        let mut data = read_at(&mut self.file, group.offset, group.bytes)?;
        let packed = group.packed_bytes as usize;
        if group.compressed {
            data = unpack_frame(&data, if packed == 0 { bytes } else { packed })?;
        }
        if packed != 0 {
            data = unpack_runs(data.get(..packed).ok_or(DAMAGED)?, at, bytes)?;
        }
        if data.len() < bytes {
            return Err(DAMAGED);
        }
        data.truncate(bytes);
        Ok(data)
    }
}

fn read_at(file: &mut BufReader<ContentFile>, at: u64, bytes: u32) -> Result<Vec<u8>, DiscError> {
    file.seek(SeekFrom::Start(at))?;
    let mut data = Vec::new();
    file.take(u64::from(bytes)).read_to_end(&mut data)?;
    if data.len() < bytes as usize {
        return Err(DiscError::Format("RVZ image is truncated"));
    }
    Ok(data)
}

fn unpack_frame(packed: &[u8], bytes: usize) -> Result<Vec<u8>, DiscError> {
    let mut out = Vec::with_capacity(bytes);
    ruzstd::decoding::StreamingDecoder::new(packed)
        .map_err(|_| DAMAGED)?
        .take(bytes as u64)
        .read_to_end(&mut out)
        .map_err(|_| DAMAGED)?;
    Ok(out)
}

/// Runs of plain bytes and of padding, each with its length before it. `at` is where the
/// chunk lies on the disc: the padding begins anew in every sector.
fn unpack_runs(mut packed: &[u8], at: u64, bytes: usize) -> Result<Vec<u8>, DiscError> {
    let mut out = Vec::with_capacity(bytes);
    while packed.len() >= 4 && out.len() < bytes {
        let word = be32(packed, 0);
        let count = (word & !TOP_BIT) as usize;
        packed = &packed[4..];
        if count > bytes - out.len() {
            return Err(DAMAGED);
        }
        if word & TOP_BIT == 0 {
            out.extend_from_slice(packed.get(..count).ok_or(DAMAGED)?);
            packed = &packed[count..];
        } else {
            let seed = packed.get(..Padding::SEED_BYTES).ok_or(DAMAGED)?;
            let skip = (at + out.len() as u64) % SECTOR_BYTES;
            Padding::new(seed).write(skip as usize, count, &mut out);
            packed = &packed[Padding::SEED_BYTES..];
        }
    }
    Ok(out)
}

/// The generator of the padding: a lagged Fibonacci generator with exclusive or, lags 32
/// and 521.
struct Padding {
    words: [u32; Self::WORDS],
}

impl Padding {
    const WORDS: usize = 521;
    const LAG: usize = 32;
    const SEED_WORDS: usize = 17;
    const SEED_BYTES: usize = Self::SEED_WORDS * 4;

    fn new(seed: &[u8]) -> Self {
        let mut words = [0; Self::WORDS];
        for (i, word) in words.iter_mut().take(Self::SEED_WORDS).enumerate() {
            *word = be32(seed, i * 4);
        }
        for i in Self::SEED_WORDS..Self::WORDS {
            words[i] = words[i - 17] << 23 ^ words[i - 16] >> 9 ^ words[i - 1];
        }
        let mut padding = Self { words };
        for _ in 0..4 {
            padding.advance();
        }
        padding
    }

    fn advance(&mut self) {
        for i in 0..Self::LAG {
            self.words[i] ^= self.words[i + Self::WORDS - Self::LAG];
        }
        for i in Self::LAG..Self::WORDS {
            self.words[i] ^= self.words[i - Self::LAG];
        }
    }

    fn write(&mut self, skip: usize, count: usize, out: &mut Vec<u8>) {
        let buffer = Self::WORDS * 4;
        for _ in 0..skip / buffer {
            self.advance();
        }
        let mut at = skip % buffer;
        for _ in 0..count {
            if at == buffer {
                self.advance();
                at = 0;
            }
            let word = self.words[at / 4];
            // The second byte really is shifted by 18.
            out.push((word >> [24, 18, 8, 0][at % 4]) as u8);
            at += 1;
        }
    }
}
