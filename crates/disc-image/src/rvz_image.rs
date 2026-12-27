//! GameCube and Wii discs in `.rvz` files: any bytes of the disc, unpacked piece by piece.
//!
//! Written from the format description `docs/WiaAndRvz.md` of the Dolphin project. All
//! numbers are big-endian. The disc is cut into chunks; each is stored plain or as a
//! zstandard frame, and may be "packed": runs of the padding that Nintendo's tools made
//! with a pseudorandom generator are kept as the generator's seed.
//!
//! The partitions of Wii discs lie in the file without their encryption and without the
//! checksums between the data. They are read as the console's drive gives them to a game:
//! only the data, see [`RvzReader::read_partition`]. On the disc itself, as `read` has it,
//! their places are zeros.
//!
//! Not read: other compression methods.

use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use content_file_source::ContentFile;

use crate::rvz_padding::unpack_runs;
use crate::DiscError;

const HEAD_BYTES: usize = 0x48;
const DISC_BYTES: usize = 0xDC;
const RAW_ENTRY_BYTES: usize = 24;
const GROUP_ENTRY_BYTES: usize = 12;
/// A key, and two areas of four numbers.
const PARTITION_ENTRY_BYTES: usize = 48;
const MAX_PARTITIONS: u32 = 64;
pub(crate) const SECTOR_BYTES: u64 = 0x8000;
/// What a sector of a partition holds beside its checksums.
const SECTOR_DATA_BYTES: u64 = 0x7C00;
/// For so much of a partition's sectors there is a list of checksums that differ.
const LIST_BYTES: u64 = 0x20_0000;
/// The longest list: a number, and two checksums with their places for each of 1664.
const MAX_LIST_BYTES: usize = 2 + 3328 * CHECKSUM_BYTES;
const CHECKSUM_BYTES: usize = 22;
const ZSTANDARD: u32 = 5;
const NOT_COMPRESSED: u32 = 0;
const MAX_CHUNK_BYTES: u32 = 32 * 1024 * 1024;
const MAX_GROUPS: u32 = 4 * 1024 * 1024;
/// Chunks kept unpacked.
const KEPT_CHUNKS: usize = 16;
pub(crate) const TOP_BIT: u32 = 0x8000_0000;

pub(crate) const DAMAGED: DiscError = DiscError::Format("damaged RVZ image");

#[derive(Clone, Copy)]
struct Group {
    offset: u64,
    bytes: u32,
    compressed: bool,
    packed_bytes: u32,
}

#[derive(Clone, Copy)]
struct Area {
    start: u64,
    bytes: u64,
    first_group: u32,
    groups: u32,
}

/// Data with addresses of its own: the disc, or a partition's.
struct Space {
    areas: Vec<Area>,
    chunk_bytes: u64,
    /// Lists of checksums before each chunk's data.
    lists: usize,
    /// Where a partition's sectors begin on the disc.
    on_disc: u64,
}

/// A disc in an RVZ file.
pub struct RvzReader {
    file: BufReader<ContentFile>,
    disc_bytes: u64,
    /// The disc, then its partitions.
    spaces: Vec<Space>,
    groups: Vec<Group>,
    head: [u8; 0x80],
    /// The most recently used comes last.
    kept: Vec<(u32, Vec<u8>)>,
}

pub(crate) fn be32(bytes: &[u8], at: usize) -> u32 {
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
        let chunk_bytes = be32(disc, 0x0C);
        let (raw_count, group_count) = (be32(disc, 0xB4), be32(disc, 0xC4));
        let partition_count = be32(disc, 0x90);
        if !(SECTOR_BYTES as u32..=MAX_CHUNK_BYTES).contains(&chunk_bytes)
            || group_count > MAX_GROUPS
            || raw_count > group_count
            || partition_count > MAX_PARTITIONS
            || partition_count != 0 && be32(disc, 0x94) != PARTITION_ENTRY_BYTES as u32
        {
            return Err(DAMAGED);
        }
        let partitions = read_at(
            &mut file,
            be64(disc, 0x98),
            partition_count * PARTITION_ENTRY_BYTES as u32,
        )?;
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
                Area {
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
        let mut spaces = vec![Space {
            areas,
            chunk_bytes: chunk_bytes.into(),
            lists: 0,
            on_disc: 0,
        }];
        let entries = partitions.as_chunks::<PARTITION_ENTRY_BYTES>().0;
        spaces.extend(entries.iter().map(|entry| partition(entry, chunk_bytes)));
        Ok(Self {
            disc_bytes: be64(&start, 0x24),
            spaces,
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
        self.read_space(0, at, out)?;
        if let Some(head) = usize::try_from(at).ok().and_then(|at| self.head.get(at..)) {
            let count = head.len().min(out.len());
            out[..count].copy_from_slice(&head[..count]);
        }
        Ok(())
    }

    /// The number of the partition whose sectors begin at `at` on the disc.
    pub fn partition_at(&self, at: u64) -> Option<usize> {
        let mut partitions = self.spaces.iter().skip(1);
        partitions.position(|space| space.on_disc == at)
    }

    /// Fills `out` with a partition's data from `at` on, as a game counts it: without the
    /// checksums. Past the end there are zeros.
    pub fn read_partition(
        &mut self,
        number: usize,
        at: u64,
        out: &mut [u8],
    ) -> Result<(), DiscError> {
        self.read_space(number + 1, at, out)
    }

    fn read_space(&mut self, number: usize, at: u64, out: &mut [u8]) -> Result<(), DiscError> {
        let mut done = 0;
        while done < out.len() {
            let here = at.saturating_add(done as u64);
            let rest = &mut out[done..];
            let space = self.spaces.get(number).ok_or(DAMAGED)?;
            let (size, lists) = (space.chunk_bytes, space.lists);
            let Some(area) = space
                .areas
                .iter()
                .find(|a| here >= a.start && here - a.start < a.bytes)
                .copied()
            else {
                let next = space.areas.iter().map(|a| a.start).filter(|&s| s > here);
                let gap = next.min().map_or(rest.len() as u64, |s| s - here);
                let count = gap.min(rest.len() as u64) as usize;
                rest[..count].fill(0);
                done += count;
                continue;
            };
            let inside = here - area.start;
            let index = inside / size;
            if index >= u64::from(area.groups) {
                return Err(DAMAGED);
            }
            let chunk_start = index * size;
            let chunk_bytes = (area.bytes - chunk_start).min(size) as usize;
            let group = area.first_group.checked_add(index as u32).ok_or(DAMAGED)?;
            let chunk = self.chunk(group, area.start + chunk_start, chunk_bytes, lists)?;
            let from = (inside - chunk_start) as usize;
            let count = (chunk_bytes - from).min(rest.len());
            rest[..count].copy_from_slice(&chunk[from..from + count]);
            done += count;
        }
        Ok(())
    }

    fn chunk(
        &mut self,
        group: u32,
        at: u64,
        bytes: usize,
        lists: usize,
    ) -> Result<&[u8], DiscError> {
        if let Some(place) = self.kept.iter().position(|(kept, _)| *kept == group) {
            let last = self.kept.len() - 1;
            self.kept[place..=last].rotate_left(1);
        } else {
            let info = *self.groups.get(group as usize).ok_or(DAMAGED)?;
            let data = self.unpack(info, at, bytes, lists)?;
            if self.kept.len() == KEPT_CHUNKS {
                self.kept.remove(0);
            }
            self.kept.push((group, data));
        }
        self.kept.last().map(|(_, data)| &data[..]).ok_or(DAMAGED)
    }

    fn unpack(
        &mut self,
        group: Group,
        at: u64,
        bytes: usize,
        lists: usize,
    ) -> Result<Vec<u8>, DiscError> {
        if group.bytes == 0 {
            return Ok(vec![0; bytes]);
        }
        if group.bytes > 2 * MAX_CHUNK_BYTES || group.packed_bytes > 2 * MAX_CHUNK_BYTES {
            return Err(DAMAGED);
        }
        let mut data = read_at(&mut self.file, group.offset, group.bytes)?;
        let packed = group.packed_bytes as usize;
        if group.compressed {
            let wanted = if packed == 0 { bytes } else { packed };
            data = unpack_frame(&data, wanted + lists * MAX_LIST_BYTES)?;
        }
        if lists != 0 {
            let mut end = 0;
            for _ in 0..lists {
                let count = data.get(end..end + 2).ok_or(DAMAGED)?;
                let count = u16::from_be_bytes([count[0], count[1]]);
                end += 2 + usize::from(count) * CHECKSUM_BYTES;
            }
            // Only what is not compressed goes on at a multiple of four.
            if !group.compressed {
                end = end.next_multiple_of(4);
            }
            data.drain(..end.min(data.len()));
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

fn partition(entry: &[u8; PARTITION_ENTRY_BYTES], chunk_bytes: u32) -> Space {
    let data = |sectors: u32| u64::from(sectors) * SECTOR_DATA_BYTES;
    let first = be32(entry, 16);
    let area = |at: usize| Area {
        start: data(be32(entry, at).saturating_sub(first)),
        bytes: data(be32(entry, at + 4)),
        first_group: be32(entry, at + 8),
        groups: be32(entry, at + 12),
    };
    Space {
        areas: vec![area(16), area(32)],
        chunk_bytes: data(chunk_bytes / SECTOR_BYTES as u32),
        lists: (u64::from(chunk_bytes) / LIST_BYTES).max(1) as usize,
        on_disc: u64::from(first) * SECTOR_BYTES,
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

#[cfg(test)]
#[path = "rvz_image_tests.rs"]
mod tests;
