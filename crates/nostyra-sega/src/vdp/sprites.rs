//! Sprites: which ones are on a line, and their pixels.

use super::pixels::*;
use super::*;

/// Room at both ends for sprites that are partly visible.
pub(super) const MARGIN: usize = 32;
pub(super) type SpriteRow = [u8; WIDTH + 2 * MARGIN];
const MAX_ON_LINE: usize = 20;

/// The sprites of each line as the table has them, in order.
#[derive(Clone)]
pub(super) struct SpriteRows {
    pub(super) stale: bool,
    counts: [u8; MAX_HEIGHT],
    numbers: Box<[[u8; MAX_ON_LINE]; MAX_HEIGHT]>,
}

impl Default for SpriteRows {
    fn default() -> Self {
        Self {
            stale: true,
            counts: [0; MAX_HEIGHT],
            numbers: Box::new([[0; MAX_ON_LINE]; MAX_HEIGHT]),
        }
    }
}

/// One sprite's part of a line, packed, because each line is compared with the last frame's.
#[derive(Clone, Copy, Default)]
struct SpritePart(u64);

impl SpritePart {
    fn new(x: u16, address: u16, step: i16, look: u8, tiles: u8, flipped: bool) -> Self {
        let places = u64::from(x) | u64::from(address) << 16 | u64::from(step as u16) << 32;
        Self(places | u64::from(look) << 48 | u64::from(tiles) << 56 | u64::from(flipped) << 63)
    }

    /// As in the table: 128 is the left edge.
    fn x(self) -> u16 {
        self.0 as u16
    }

    /// Address of a tile's row, counted from the left.
    fn address(self, tile: u8) -> u16 {
        let step = (self.0 >> 32) as u16;
        ((self.0 >> 16) as u16).wrapping_add(step.wrapping_mul(tile.into()))
    }

    fn look(self) -> u8 {
        (self.0 >> 48) as u8
    }

    fn tiles(self) -> u8 {
        (self.0 >> 56) as u8 & 0x7F
    }

    fn flipped(self) -> bool {
        self.0 >> 63 != 0
    }
}

/// What of the sprites is visible on a line.
#[derive(Clone, Copy, Default)]
pub(super) struct SpriteList {
    count: usize,
    parts: [SpritePart; MAX_ON_LINE],
}

impl PartialEq for SpriteList {
    fn eq(&self, other: &Self) -> bool {
        let same = |(one, two): (&SpritePart, &SpritePart)| one.0 == two.0;
        self.count == other.count
            && (self.parts[..self.count].iter())
                .zip(&other.parts)
                .all(same)
    }
}

impl Vdp {
    fn sprite_table_address(&self) -> u32 {
        let mask = if self.h40() { 0x7E } else { 0x7F };
        u32::from(self.registers[5] & mask) << 9
    }

    fn max_sprites(&self) -> usize {
        if self.h40() {
            80
        } else {
            64
        }
    }

    /// The chip keeps a copy of position, size and link of each sprite, which only writes
    /// to the table change.
    #[inline]
    pub(super) fn update_sprite_table(&mut self, at: usize, value: u32, bits: u32) {
        let place = at.wrapping_sub(self.sprite_table_address() as usize >> 2) & 0x3FFF;
        if place / 2 < self.max_sprites() {
            let entry = &mut self.sprite_table[place / 2];
            let new = *entry & !bits | value & bits;
            if *entry != new {
                *entry = new;
                self.rows.stale = true;
            }
        }
    }

    /// Sorts the sprites into the lines they are on.
    fn update_rows(&mut self) {
        self.rows.stale = false;
        self.rows.counts.fill(0);
        let max = self.max_sprites();
        let on_line = max / 4;
        let double = self.double_lines();
        let mut number = 0;
        for _ in 0..max {
            let entry = self.sprite_table[number];
            let (top, height) = place(entry, double);
            for line in top.max(0)..(top + height).min(MAX_HEIGHT as i32) {
                let line = line as usize;
                let count = &mut self.rows.counts[line];
                if usize::from(*count) < on_line {
                    self.rows.numbers[line][usize::from(*count)] = number as u8;
                }
                *count = count.saturating_add(1);
            }
            number = (entry & 0x7F) as usize;
            if number == 0 || number >= max {
                break;
            }
        }
    }

    /// Also notes whether there are too many.
    pub(super) fn sprites_of_line(&mut self, line: usize) -> SpriteList {
        if self.rows.stale {
            self.update_rows();
        }
        let mut list = SpriteList::default();
        let table = self.sprite_table_address();
        let (on_line, double) = (self.max_sprites() / 4, self.double_lines());
        let count = usize::from(self.rows.counts[line]);
        if count > on_line {
            self.flags |= TOO_MANY_SPRITES;
        }
        let mut tiles_left = self.width() as u32 / 8;
        // A sprite at the very left hides all that follow, but not if it is the first one.
        let mut can_hide = std::mem::take(&mut self.cut_off);
        let mut hidden = false;
        for at in 0..count.min(on_line) {
            let number = usize::from(self.rows.numbers[line][at]);
            let entry = self.sprite_table[number];
            let rest = self.vram[(table as usize / 4 + number * 2 + 1) & 0x3FFF];
            let (name, x) = ((rest >> 16) as u16, rest as u16 & 0x1FF);
            if x == 0 {
                hidden |= can_hide;
            } else {
                can_hide = true;
            }
            let (across, down) = ((entry >> 10 & 3) + 1, (entry >> 8 & 3) + 1);
            let tiles = across.min(tiles_left);
            tiles_left -= tiles;
            if !hidden && x > 128 - 32 && usize::from(x) < 128 + self.width() {
                let (top, _) = place(entry, double);
                let mut row = (line as i32 - top) as u32;
                let tile_bytes = if double {
                    row = (row * 2) | u32::from(self.odd_field);
                    64
                } else {
                    32
                };
                let height = down * tile_bytes / 4;
                if name & 0x1000 != 0 {
                    row = height - 1 - row;
                }
                let step = (down * tile_bytes) as i16;
                let flipped = name & 0x800 != 0;
                let mut address = u32::from(name & 0x7FF) * tile_bytes + row * 4;
                if flipped {
                    address += (across - 1) * step as u32;
                }
                let step = if flipped { -step } else { step };
                let look = ((name >> 13 & 3) as u8 * 0x10) | ((name >> 15) as u8 * FRONT);
                list.parts[list.count] =
                    SpritePart::new(x, address as u16, step, look, tiles as u8, flipped);
                list.count += 1;
            }
            if tiles < across || tiles_left == 0 && at + 1 < count.min(on_line) {
                self.flags |= TOO_MANY_SPRITES;
                self.cut_off = true;
                break;
            }
        }
        list
    }

    /// Eight pixels of a sprite.
    #[inline]
    fn sprite_pixels(&self, part: SpritePart, tile: u8) -> (u64, u16) {
        let address = part.address(tile);
        let pattern = self.vram[usize::from(address >> 2)];
        (spread(pattern, part.flipped()), address)
    }

    /// Whether two sprites touch each other with visible pixels.
    pub(super) fn check_collision(&mut self, list: &SpriteList) {
        if self.flags & COLLISION != 0 || list.count < 2 {
            return;
        }
        let parts = &list.parts[..list.count];
        // Most sprites lie side by side.
        let mut covered = [0_u64; 8];
        let apart = parts.iter().all(|&part| {
            let mask = (1 << (u32::from(part.tiles()) * 8)) - 1;
            claim(&mut covered, part.x(), mask)
        });
        if apart {
            return;
        }
        let mut covered = [0_u64; 8];
        let apart = parts.iter().all(|&part| {
            (0..part.tiles()).all(|tile| {
                let bits = opaque(self.sprite_pixels(part, tile).0) & 0x8040_2010_0804_0201;
                let bits = (bits.wrapping_mul(all(1)) >> 56) & 0xFF;
                claim(&mut covered, part.x() + u16::from(tile) * 8, bits)
            })
        });
        if !apart {
            self.flags |= COLLISION;
        }
    }

    /// Returns the KiB of video memory that were used.
    pub(super) fn draw_sprites(&self, list: &SpriteList, row: &mut SpriteRow) -> u64 {
        let mut pages = 0;
        for &part in &list.parts[..list.count] {
            for tile in 0..part.tiles() {
                let at = usize::from(part.x()) + usize::from(tile) * 8 - (128 - MARGIN);
                if at + 8 > row.len() {
                    break;
                }
                let (pixels, address) = self.sprite_pixels(part, tile);
                pages |= 1 << (address >> 10);
                if pixels == 0 {
                    continue;
                }
                let before = load(row, at);
                let free = opaque(pixels) & !opaque(before);
                save(row, at, before | (pixels | all(part.look())) & free);
            }
        }
        pages
    }
}

/// First line and number of lines, in lines of one field.
fn place(entry: u32, double: bool) -> (i32, i32) {
    let height = ((entry >> 8 & 3) as i32 + 1) * 8;
    if double {
        (((entry >> 16 & 0x3FF) as i32 - 256) >> 1, height)
    } else {
        ((entry >> 16 & 0x1FF) as i32 - 128, height)
    }
}

/// Marks up to 32 pixels from `x`; `false` if one of them was taken.
#[inline]
fn claim(covered: &mut [u64; 8], x: u16, mask: u64) -> bool {
    let (at, shift) = (usize::from(x >> 6), x & 63);
    let mask = u128::from(mask) << shift;
    let parts = [(at, mask as u64), (at + 1, (mask >> 64) as u64)];
    let mut free = true;
    for (at, bits) in parts {
        if let Some(cell) = covered.get_mut(at) {
            free &= *cell & bits == 0;
            *cell |= bits;
        }
    }
    free
}
