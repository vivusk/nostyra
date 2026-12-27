//! Pictures on their way into the chip's memory, out of it, and inside of it.

use super::memory::{address, depth, Pages, CT24, Z24};
use super::registers::bits;
use super::scene::{Move, Upload, Work};
use super::Gs;

/// A picture on its way in.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Transfer {
    pub active: bool,
    pub format: u32,
    pub base: u32,
    pub width: u32,
    pub left: u32,
    pub top: u32,
    pub size: [u32; 2],
    /// The next pixel.
    pub x: u32,
    pub y: u32,
    /// Bytes that are not a whole pixel yet.
    pub rest: Vec<u8>,
    /// Blocks written so far, with the words' changed bits.
    pub blocks: Vec<(u32, [u32; 64])>,
}

impl Gs {
    pub(super) fn start_transfer(&mut self) {
        self.finish_transfer();
        let reg = &self.reg;
        let (buffer, position) = (reg.bitbltbuf, reg.trxpos);
        let size = [bits(reg.trxreg, 0, 12), bits(reg.trxreg, 32, 12)];
        match reg.trxdir & 3 {
            0 => {
                self.transfer = Transfer {
                    active: size[0] > 0 && size[1] > 0,
                    format: bits(buffer, 56, 6),
                    base: bits(buffer, 32, 14),
                    width: bits(buffer, 48, 6),
                    left: bits(position, 32, 11),
                    top: bits(position, 48, 11),
                    size,
                    ..Transfer::default()
                };
            }
            1 => self.send_back(buffer, position, size),
            2 => self.move_inside(buffer, position, size),
            _ => {}
        }
    }

    /// Data for the picture on its way in.
    pub fn receive(&mut self, data: &[u8]) {
        let mut transfer = std::mem::take(&mut self.transfer);
        if !transfer.active {
            self.transfer = transfer;
            return;
        }
        let (pixel_bits, _) = depth(transfer.format);
        let joined;
        let data = if transfer.rest.is_empty() {
            data
        } else {
            joined = [&transfer.rest[..], data].concat();
            &joined[..]
        };
        let count = data.len() * 8 / pixel_bits as usize;
        let mask = if pixel_bits == 32 {
            u32::MAX
        } else {
            (1 << pixel_bits) - 1
        };
        let mut used = 0;
        for i in 0..count {
            let value = match pixel_bits {
                32 => u32::from_le_bytes([
                    data[i * 4],
                    data[i * 4 + 1],
                    data[i * 4 + 2],
                    data[i * 4 + 3],
                ]),
                24 => u32::from_le_bytes([data[i * 3], data[i * 3 + 1], data[i * 3 + 2], 0]),
                16 => u32::from(u16::from_le_bytes([data[i * 2], data[i * 2 + 1]])),
                8 => u32::from(data[i]),
                _ => u32::from(data[i / 2]) >> (i % 2 * 4) & 15,
            };
            self.put(&mut transfer, value, mask);
            used = i + 1;
            transfer.x += 1;
            if transfer.x == transfer.size[0] {
                transfer.x = 0;
                transfer.y += 1;
                if transfer.y == transfer.size[1] {
                    transfer.active = false;
                    break;
                }
            }
        }
        transfer.rest = if transfer.active {
            data[used * pixel_bits as usize / 8..].to_vec()
        } else {
            Vec::new()
        };
        let over = !transfer.active;
        self.transfer = transfer;
        if over {
            self.finish_transfer();
        }
    }

    fn put(&mut self, transfer: &mut Transfer, value: u32, mask: u32) {
        let (x, y) = (
            transfer.left + transfer.x & 2047,
            transfer.top + transfer.y & 2047,
        );
        let (word, shift) = address(transfer.format, transfer.base, transfer.width, x, y);
        self.memory[word] = self.memory[word] & !(mask << shift) | value << shift;
        let block = word as u32 / 64;
        // Neighbours are mostly in the same block, or in the ones of the line before.
        let found = transfer
            .blocks
            .iter()
            .rposition(|(number, _)| *number == block);
        let at = found.unwrap_or_else(|| {
            transfer.blocks.push((block, [0; 64]));
            transfer.blocks.len() - 1
        });
        transfer.blocks[at].1[word % 64] |= mask << shift;
    }

    /// Hands what has come in so far to the graphics card.
    pub(super) fn finish_transfer(&mut self) {
        let blocks = std::mem::take(&mut self.transfer.blocks);
        if !blocks.is_empty() {
            self.upload(&blocks);
        }
    }

    fn upload(&mut self, blocks: &[(u32, [u32; 64])]) {
        let mut pages = Pages::default();
        for (block, _) in blocks {
            pages.add(block / 32);
        }
        if pages.meets(&self.touched.read) || pages.meets(&self.touched.written) {
            self.close();
        }
        let joins =
            !pages.meets(&self.uploaded) && matches!(self.scene.work.last(), Some(Work::Upload(_)));
        if !joins {
            self.scene.work.push(Work::Upload(Upload::default()));
            self.uploaded = Pages::default();
        }
        self.uploaded.join(&pages);
        self.counts.uploads += 1;
        for (block, masks) in blocks {
            let from = *block as usize * 64;
            let whole = masks.iter().all(|mask| *mask == u32::MAX);
            if whole {
                self.made_fresh(*block);
            }
            let Some(Work::Upload(upload)) = self.scene.work.last_mut() else {
                return;
            };
            if whole {
                upload.blocks.push(*block);
                upload
                    .words
                    .extend_from_slice(&self.memory[from..from + 64]);
                self.counts.upload_words += 64;
                continue;
            }
            for (i, mask) in masks.iter().enumerate().filter(|(_, mask)| **mask != 0) {
                let value = self.memory[from + i] & mask;
                upload.parts.push([(from + i) as u32, *mask, value]);
                self.counts.upload_words += 1;
            }
        }
    }

    /// A program reads a picture back.
    fn send_back(&mut self, buffer: u64, position: u64, size: [u32; 2]) {
        let (base, width, format) = (
            bits(buffer, 0, 14),
            bits(buffer, 16, 6),
            bits(buffer, 24, 6),
        );
        let (left, top) = (bits(position, 0, 11), bits(position, 16, 11));
        let area = [left, top, left + size[0], top + size[1]];
        self.refresh(&Pages::of(format, base, width, area));
        self.outgoing.clear();
        let (pixel_bits, _) = depth(format);
        let mut half = None;
        for y in top..top + size[1] {
            for x in left..left + size[0] {
                let (word, shift) = address(format, base, width, x & 2047, y & 2047);
                let value = self.memory[word] >> shift;
                if pixel_bits == 4 {
                    match half.take() {
                        None => half = Some(value as u8 & 15),
                        Some(low) => self.outgoing.push(low | (value as u8) << 4),
                    }
                } else {
                    let bytes = value.to_le_bytes();
                    self.outgoing
                        .extend_from_slice(&bytes[..pixel_bits as usize / 8]);
                }
            }
        }
        // Whatever reads it takes sixteen bytes at a time.
        self.outgoing
            .resize(self.outgoing.len().next_multiple_of(16), 0);
    }

    fn move_inside(&mut self, buffer: u64, position: u64, size: [u32; 2]) {
        let from = [
            bits(buffer, 0, 14),
            bits(buffer, 16, 6),
            bits(buffer, 24, 6),
            bits(position, 0, 11),
            bits(position, 16, 11),
        ];
        let to = [
            bits(buffer, 32, 14),
            bits(buffer, 48, 6),
            bits(buffer, 56, 6),
            bits(position, 32, 11),
            bits(position, 48, 11),
        ];
        if size[0] == 0 || size[1] == 0 {
            return;
        }
        let order = bits(position, 59, 2);
        let area = |[_, _, _, x, y]: [u32; 5]| [x, y, x + size[0], y + size[1]];
        let source = Pages::of(from[2], from[0], from[1], area(from));
        let target = Pages::of(to[2], to[0], to[1], area(to));
        let known = (0..super::memory::BLOCKS)
            .filter(|block| source.has(block / 32))
            .all(|block| !self.is_stale(block));
        if known {
            return self.move_known(from, to, size, order);
        }
        self.close();
        self.uploaded = Pages::default();
        for page in 0..super::memory::PAGES as u32 {
            if target.has(page) {
                self.stale[page as usize / 2] |= 0xFFFF_FFFF << (page % 2 * 32);
            }
        }
        self.scene.work.push(Work::Move(Move {
            from,
            to,
            size,
            order,
        }));
    }

    /// A copy of what programs put there themselves.
    fn move_known(&mut self, from: [u32; 5], to: [u32; 5], size: [u32; 2], order: u32) {
        let (pixel_bits, _) = depth(from[2]);
        let mask = if pixel_bits == 32 {
            u32::MAX
        } else {
            (1 << pixel_bits) - 1
        };
        let mut transfer = Transfer {
            active: true,
            format: to[2],
            base: to[0],
            width: to[1],
            left: to[3],
            top: to[4],
            size,
            ..Transfer::default()
        };
        for y in 0..size[1] {
            for x in 0..size[0] {
                // The order matters where source and target overlap.
                let x = if order & 2 != 0 { size[0] - 1 - x } else { x };
                let y = if order & 1 != 0 { size[1] - 1 - y } else { y };
                let (word, shift) = address(
                    from[2],
                    from[0],
                    from[1],
                    from[3] + x & 2047,
                    from[4] + y & 2047,
                );
                let value = self.memory[word] >> shift & mask;
                (transfer.x, transfer.y) = (x, y);
                self.put(&mut transfer, value, mask);
            }
        }
        self.upload(&transfer.blocks);
    }

    /// Whether a picture on its way in has pixels of 24 bits, three to twelve bytes.
    pub fn receives_24(&self) -> bool {
        matches!(self.transfer.format, CT24 | Z24)
    }
}
