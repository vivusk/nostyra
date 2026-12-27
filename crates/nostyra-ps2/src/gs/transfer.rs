//! Pictures on their way into the chip's memory, out of it, and inside of it.

use super::memory::{
    address, block_of, block_shape, block_table, depth, format_of, Pages, CT24, Z24,
};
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

kept!(Transfer { active, format, base, width, left, top, size, x, y, rest } but blocks);

/// A picture on its way out.
#[derive(Clone, Copy)]
pub(super) struct Fetch {
    format: u32,
    base: u32,
    width: u32,
    /// Left, top, right, bottom.
    area: [u32; 4],
    /// How many answers of the graphics card it still waits for.
    pub answers: u32,
}

impl Transfer {
    pub fn is_possible(&self) -> bool {
        let inside = self.x < self.size[0] && self.y < self.size[1];
        (!self.active || inside)
            && self.size.iter().all(|size| *size < 1 << 12)
            && self.left.max(self.top) < 1 << 11
            && self.width < 1 << 6
            && self.base < 1 << 14
            && self.format < 1 << 6
            && self.rest.len() < 4
    }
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
                    format: format_of(bits(buffer, 56, 6)),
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
        while used < count && transfer.active {
            let left = (transfer.size[0] - transfer.x) as usize;
            let run = left.min(count - used);
            match pixel_bits {
                32 => self.put_run(&mut transfer, run, mask, |i| {
                    let at = (used + i) * 4;
                    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
                }),
                24 => self.put_run(&mut transfer, run, mask, |i| {
                    let at = (used + i) * 3;
                    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], 0])
                }),
                16 => self.put_run(&mut transfer, run, mask, |i| {
                    let at = (used + i) * 2;
                    u32::from(u16::from_le_bytes([data[at], data[at + 1]]))
                }),
                8 => self.put_run(&mut transfer, run, mask, |i| u32::from(data[used + i])),
                _ => self.put_run(&mut transfer, run, mask, |i| {
                    let at = used + i;
                    u32::from(data[at / 2]) >> (at % 2 * 4) & 15
                }),
            }
            used += run;
            transfer.x += run as u32;
            if transfer.x == transfer.size[0] {
                transfer.x = 0;
                transfer.y += 1;
                transfer.active = transfer.y != transfer.size[1];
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

    /// Puts pixels of one line where they belong, from the transfer's place on.
    #[inline(always)]
    fn put_run(
        &mut self,
        transfer: &mut Transfer,
        count: usize,
        mask: u32,
        value: impl Fn(usize) -> u32,
    ) {
        let format = transfer.format;
        let across = 1 << block_shape(format).0;
        let y = (transfer.top + transfer.y) & 2047;
        let line = &block_table(format)[y as usize & ((1 << block_shape(format).1) - 1)];
        let mut done = 0;
        while done < count {
            let x = (transfer.left + transfer.x + done as u32) & 2047;
            let inside = x & (across - 1);
            let run = ((across - inside) as usize).min(count - done);
            let block = block_of(format, transfer.base, transfer.width, x, y);
            let at = self.entry(transfer, block);
            let masks = &mut transfer.blocks[at].1;
            let words = &mut self.memory[block as usize * 64..][..64];
            for (i, place) in line[inside as usize..][..run].iter().enumerate() {
                let (word, shift) = (usize::from(place >> 5) & 63, place & 31);
                words[word] = words[word] & !(mask << shift) | value(done + i) << shift;
                masks[word] |= mask << shift;
            }
            done += run;
        }
    }

    /// Where the transfer notes what it changed in a block.
    fn entry(&mut self, transfer: &mut Transfer, block: u32) -> usize {
        let known = &mut self.transfer_places[block as usize];
        let at = *known as usize;
        if transfer.blocks.get(at).is_some_and(|(b, _)| *b == block) {
            return at;
        }
        *known = transfer.blocks.len() as u16;
        transfer.blocks.push((block, [0; 64]));
        *known as usize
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
            format_of(bits(buffer, 24, 6)),
        );
        let (left, top) = (bits(position, 0, 11), bits(position, 16, 11));
        let area = [left, top, left + size[0], top + size[1]];
        let pages = Pages::of(format, base, width, area);
        self.refresh(&pages);
        let fetch = Fetch {
            format,
            base,
            width,
            area,
            answers: self.unanswered,
        };
        if fetch.answers > 0 && !self.out_of_date(&pages).is_empty() {
            self.fetch = Some(fetch);
        } else {
            self.hand_out(&fetch);
        }
    }

    /// What the program reads back; it is there even if the graphics card has not answered.
    pub fn outgoing(&mut self) -> &mut Vec<u8> {
        if let Some(fetch) = self.fetch {
            self.hand_out(&fetch);
        }
        &mut self.outgoing
    }

    pub(super) fn hand_out(&mut self, fetch: &Fetch) {
        let Fetch {
            format,
            base,
            width,
            area: [left, top, right, bottom],
            ..
        } = *fetch;
        self.fetch = None;
        self.outgoing.clear();
        let (pixel_bits, _) = depth(format);
        let mut half = None;
        for y in top..bottom {
            for x in left..right {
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
            format_of(bits(buffer, 24, 6)),
            bits(position, 0, 11),
            bits(position, 16, 11),
        ];
        let to = [
            bits(buffer, 32, 14),
            bits(buffer, 48, 6),
            format_of(bits(buffer, 56, 6)),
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
                    (from[3] + x) & 2047,
                    (from[4] + y) & 2047,
                );
                let value = self.memory[word] >> shift & mask;
                (transfer.x, transfer.y) = (x, y);
                self.put_run(&mut transfer, 1, mask, |_| value);
            }
        }
        self.upload(&transfer.blocks);
    }

    /// Whether a picture on its way in has pixels of 24 bits, three to twelve bytes.
    pub fn receives_24(&self) -> bool {
        matches!(self.transfer.format, CT24 | Z24)
    }
}
