//! GameCube discs in `.ciso` and `.gcz` files: any bytes of the disc. Both are cut into
//! blocks of one size. The fields are in the table of `nintendo_disc_containers`.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use content_file_source::ContentFile;
use flate2::read::ZlibDecoder;

use crate::DiscError;

const CISO_MAP_BYTES: usize = 0x7FF8;
const GCZ_HEAD_BYTES: usize = 32;
const STORED_PLAIN: u64 = 1 << 63;
const MAX_BLOCK_BYTES: usize = 32 * 1024 * 1024;
const DAMAGED: DiscError = DiscError::Format("damaged disc image");

/// Where a block lies in the file.
#[derive(Clone, Copy)]
enum Block {
    /// Not in the file; all zeros.
    Left,
    Plain(u64),
    /// Where, and how many bytes.
    Packed(u64, usize),
}

/// A disc in blocks.
pub struct BlockImageReader {
    file: ContentFile,
    blocks: Vec<Block>,
    /// The block unpacked last.
    number: usize,
    data: Vec<u8>,
}

impl BlockImageReader {
    /// `None` if the file is of another kind.
    pub fn open(path: &Path) -> Result<Option<Self>, DiscError> {
        let mut file = content_file_source::open(path)?;
        let mut head = [0; GCZ_HEAD_BYTES];
        file.read_exact(&mut head)?;
        let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| head[at + i]));
        let (block_bytes, blocks) = match &head[..4] {
            b"CISO" => {
                let bytes = word(4) as usize;
                file.seek(SeekFrom::Start(8))?;
                (bytes, ciso_blocks(&mut file, bytes)?)
            }
            [0x01, 0xC0, 0x0B, 0xB1] => {
                let end = u64::from(word(8)) | u64::from(word(12)) << 32;
                let blocks = gcz_blocks(&mut file, word(28) as usize, end)?;
                (word(24) as usize, blocks)
            }
            _ => return Ok(None),
        };
        if !(0x80..=MAX_BLOCK_BYTES).contains(&block_bytes) {
            return Err(DAMAGED);
        }
        Ok(Some(Self {
            file,
            blocks,
            number: usize::MAX,
            data: vec![0; block_bytes],
        }))
    }

    /// Reads bytes of the disc. What lies behind its last block is an error.
    pub fn read(&mut self, at: u64, out: &mut [u8]) -> Result<(), DiscError> {
        let length = self.data.len() as u64;
        let (mut number, mut inside) = ((at / length) as usize, (at % length) as usize);
        let mut out = out;
        while !out.is_empty() {
            if self.number != number {
                self.unpack(number)?;
            }
            let count = out.len().min(self.data.len() - inside);
            let (now, later) = out.split_at_mut(count);
            now.copy_from_slice(&self.data[inside..inside + count]);
            (out, number, inside) = (later, number + 1, 0);
        }
        Ok(())
    }

    fn unpack(&mut self, number: usize) -> Result<(), DiscError> {
        let block = *self.blocks.get(number).ok_or(DAMAGED)?;
        self.number = usize::MAX;
        match block {
            Block::Left => self.data.fill(0),
            Block::Plain(at) => {
                self.file.seek(SeekFrom::Start(at))?;
                // The last block can be shorter.
                let count = fill(&mut self.file, &mut self.data)?;
                self.data[count..].fill(0);
            }
            Block::Packed(at, bytes) => {
                self.file.seek(SeekFrom::Start(at))?;
                let packed = (&mut self.file).take(bytes as u64);
                let count = fill(&mut ZlibDecoder::new(packed), &mut self.data)?;
                self.data[count..].fill(0);
            }
        }
        self.number = number;
        Ok(())
    }
}

/// Reads until the buffer is full or the source ends.
fn fill(from: &mut impl Read, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut count = 0;
    while count < buffer.len() {
        match from.read(&mut buffer[count..])? {
            0 => break,
            more => count += more,
        }
    }
    Ok(count)
}

fn ciso_blocks(file: &mut ContentFile, block_bytes: usize) -> Result<Vec<Block>, DiscError> {
    let mut map = vec![0; CISO_MAP_BYTES];
    file.read_exact(&mut map)?;
    let mut at = 8 + CISO_MAP_BYTES as u64;
    Ok(map
        .iter()
        .map(|&there| {
            if there != 1 {
                return Block::Left;
            }
            let block = Block::Plain(at);
            at += block_bytes as u64;
            block
        })
        .collect())
}

fn gcz_blocks(file: &mut ContentFile, count: usize, end: u64) -> Result<Vec<Block>, DiscError> {
    // A place of 8 bytes and a checksum of 4 for each block.
    let table = (count as u64).checked_mul(12).ok_or(DAMAGED)?;
    let length = file.seek(SeekFrom::End(0))?;
    if table > length {
        return Err(DAMAGED);
    }
    file.seek(SeekFrom::Start(GCZ_HEAD_BYTES as u64))?;
    let mut places = vec![0; count * 8];
    file.read_exact(&mut places)?;
    let mut places: Vec<u64> = places
        .as_chunks::<8>()
        .0
        .iter()
        .map(|b| u64::from_le_bytes(*b))
        .collect();
    places.push(end);
    let data = GCZ_HEAD_BYTES as u64 + table;
    places
        .windows(2)
        .map(|pair| {
            let [from, to] = [pair[0], pair[1]].map(|place| place & !STORED_PLAIN);
            let bytes = to.checked_sub(from).ok_or(DAMAGED)? as usize;
            let at = data.checked_add(from).ok_or(DAMAGED)?;
            if bytes > 2 * MAX_BLOCK_BYTES {
                return Err(DAMAGED);
            }
            Ok(if pair[0] & STORED_PLAIN != 0 {
                Block::Plain(at)
            } else {
                Block::Packed(at, bytes)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const BLOCK: usize = 0x200;

    /// A disc of three blocks, of which the second is empty.
    fn disc() -> Vec<u8> {
        let mut disc: Vec<u8> = (0..BLOCK * 3).map(|i| (i * 7 / 3) as u8).collect();
        disc[BLOCK..BLOCK * 2].fill(0);
        disc
    }

    fn check(file: &[u8]) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("disc");
        std::fs::write(&path, file).unwrap();
        let mut image = BlockImageReader::open(&path).unwrap().unwrap();
        let mut read = vec![0; BLOCK * 2 + 0x10];
        image.read(0x1F0, &mut read).unwrap();
        assert!(read == disc()[0x1F0..][..read.len()]);
    }

    #[test]
    fn a_ciso_leaves_blocks_out() {
        let mut file = b"CISO".to_vec();
        file.extend((BLOCK as u32).to_le_bytes());
        let mut map = vec![0; CISO_MAP_BYTES];
        (map[0], map[2]) = (1, 1);
        file.extend(map);
        file.extend(&disc()[..BLOCK]);
        file.extend(&disc()[BLOCK * 2..]);
        check(&file);
    }

    #[test]
    fn a_gcz_has_packed_and_plain_blocks() {
        let pack = |data: &[u8]| {
            let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
            packer.write_all(data).unwrap();
            packer.finish().unwrap()
        };
        let disc = disc();
        let parts = [
            pack(&disc[..BLOCK]),
            pack(&disc[BLOCK..BLOCK * 2]),
            disc[BLOCK * 2..].to_vec(),
        ];
        let mut file = 0xB10B_C001_u32.to_le_bytes().to_vec();
        file.extend([0; 4]);
        let total: usize = parts.iter().map(Vec::len).sum();
        file.extend((total as u64).to_le_bytes());
        file.extend((disc.len() as u64).to_le_bytes());
        file.extend((BLOCK as u32).to_le_bytes());
        file.extend(3_u32.to_le_bytes());
        let second = parts[0].len() as u64;
        let third = second + parts[1].len() as u64;
        for place in [0, second, third | STORED_PLAIN] {
            file.extend(place.to_le_bytes());
        }
        file.extend([0; 12]);
        file.extend(parts.concat());
        check(&file);
    }
}
