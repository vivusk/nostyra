//! Sprites of all modes. Which sprites are on which line is worked out once and kept until
//! the video memory changes.

use super::tiles::{all, opaque, planes, spread};
use super::{Blocks, Video8, COLLISION, MAX_HEIGHT, TOO_MANY_SPRITES, WIDTH};

/// Room for sprites that stick out on the left.
pub(super) const LEFT: usize = 32;
/// A line of sprite pixels; 0 is transparent.
pub(super) type SpriteLine = [u8; LEFT + WIDTH + LEFT];

/// Ends the list of sprites.
const LAST: u8 = 0xD0;

#[derive(Clone, Copy, Default)]
struct Row {
    count: u8,
    sprites: [u8; 8],
    /// The sprite that found no more room.
    left_over: Option<u8>,
}

pub(super) struct SpriteRows {
    pub(super) stale: bool,
    rows: Box<[Row; MAX_HEIGHT]>,
    /// The last sprite looked at, for the status register of the older modes.
    last: u8,
}

impl Default for SpriteRows {
    fn default() -> Self {
        Self {
            stale: true,
            rows: Box::new([Row::default(); MAX_HEIGHT]),
            last: 0,
        }
    }
}

impl Video8 {
    pub(super) fn sprite_table(&self) -> usize {
        if self.mode4() {
            usize::from(self.registers[5] & 0x7E) << 7
        } else {
            usize::from(self.registers[5] & 0x7F) << 7
        }
    }

    fn zoom(&self) -> usize {
        usize::from(self.registers[1] & 1)
    }

    /// Lines per sprite before zooming.
    fn sprite_height(&self) -> usize {
        if self.registers[1] & 2 != 0 {
            16
        } else {
            8
        }
    }

    fn find_rows(&mut self) {
        let mode4 = self.mode4();
        let (count, spacing, room) = if mode4 { (64, 1, 8) } else { (32, 4, 4) };
        let (table, height) = (self.sprite_table(), self.height());
        let size = self.sprite_height() << self.zoom();
        self.rows.rows.fill(Row::default());
        self.rows.stale = false;
        self.rows.last = count - 1;
        for sprite in 0..count {
            let y = self.vram[(table + usize::from(sprite) * spacing) & 0x3FFF];
            if y == LAST && height == 192 {
                self.rows.last = sprite;
                break;
            }
            for line in 0..size {
                let line = (usize::from(y) + 1 + line) & 0xFF;
                let Some(row) = self.rows.rows[..height].get_mut(line) else {
                    continue;
                };
                if row.count == room {
                    row.left_over.get_or_insert(sprite);
                } else {
                    row.sprites[usize::from(row.count)] = sprite;
                    row.count += 1;
                }
            }
        }
    }

    #[inline]
    pub(super) fn refresh_rows(&mut self) {
        if self.rows.stale {
            self.find_rows();
        }
    }

    /// Sets the status flags for the sprites on a line.
    pub(super) fn check_sprites(&mut self, line: usize) {
        self.refresh_rows();
        let row = self.rows.rows[line];
        if let Some(sprite) = row.left_over {
            if !self.mode4() && self.status & TOO_MANY_SPRITES == 0 {
                self.status = self.status & 0xE0 | sprite;
            }
            self.status |= TOO_MANY_SPRITES;
        } else if !self.mode4() && self.status & TOO_MANY_SPRITES == 0 {
            self.status = self.status & 0xE0 | self.rows.last;
        }
        if row.count > 1 && self.status & COLLISION == 0 {
            let mut pixels = [0; LEFT + WIDTH + LEFT];
            if self.place_sprites(line, &mut pixels) {
                self.status |= COLLISION;
            }
        }
    }

    /// The table entries of the sprites on a line; the rows must be up to date, see
    /// [`Self::refresh_rows`].
    pub(super) fn sprites_on(&self, line: usize) -> [[u8; 4]; 8] {
        let row = &self.rows.rows[line];
        let table = self.sprite_table();
        let mut entries = [[0; 4]; 8];
        let sprites = &row.sprites[..usize::from(row.count).min(8)];
        for (entry, &sprite) in entries.iter_mut().zip(sprites) {
            let sprite = usize::from(sprite);
            *entry = if self.mode4() {
                let at = table + 128 + sprite * 2;
                // The mark tells a sprite in the corner from none.
                [
                    self.vram[table + sprite],
                    self.vram[at],
                    self.vram[at + 1],
                    1,
                ]
            } else {
                std::array::from_fn(|i| self.vram[(table + sprite * 4 + i) & 0x3FFF])
            };
        }
        entries
    }

    /// The sprites of a line and where their patterns are. The rows must be up to date.
    pub(super) fn sprite_line(&self, line: usize) -> Option<(SpriteLine, Blocks)> {
        let row = &self.rows.rows[line];
        if row.count == 0 {
            return None;
        }
        let mut pixels = [0; LEFT + WIDTH + LEFT];
        self.place_sprites(line, &mut pixels);
        let mut blocks = 0;
        for &sprite in &row.sprites[..usize::from(row.count).min(8)] {
            let sprite = usize::from(sprite);
            let at = if self.mode4() {
                self.mode4_pattern(sprite)
            } else {
                self.tms_pattern(sprite)
            };
            blocks |= 1 << (at >> 8 & 0x3F);
        }
        Some((pixels, blocks))
    }

    /// Where the pattern of a sprite starts. All of it is in the same 256 bytes.
    fn mode4_pattern(&self, sprite: usize) -> usize {
        let mut tile = usize::from(self.vram[self.sprite_table() + 129 + sprite * 2]);
        tile |= usize::from(self.registers[6] & 4) << 6;
        if self.sprite_height() == 16 {
            tile &= !1;
        }
        tile * 32
    }

    fn tms_pattern(&self, sprite: usize) -> usize {
        let name = self.vram[(self.sprite_table() + sprite * 4 + 2) & 0x3FFF];
        let large = self.sprite_height() == 16;
        let name = usize::from(if large { name & 0xFC } else { name });
        (usize::from(self.registers[6] & 7) << 11) + name * 8
    }

    /// Puts the sprites of a line on `out`, the first one on top. True if two overlap.
    fn place_sprites(&self, line: usize, out: &mut SpriteLine) -> bool {
        let row = &self.rows.rows[line];
        let table = self.sprite_table();
        let mut overlap = false;
        for &sprite in &row.sprites[..usize::from(row.count & 15).min(8)] {
            overlap |= if self.mode4() {
                self.place_mode4(line, table, sprite.into(), out)
            } else {
                self.place_tms(line, table, sprite.into(), out)
            };
        }
        overlap
    }

    /// The line within the sprite.
    fn sprite_row(&self, line: usize, y: u8) -> usize {
        (line.wrapping_sub(usize::from(y) + 1) & 0xFF) >> self.zoom()
    }

    fn place_mode4(&self, line: usize, table: usize, sprite: usize, out: &mut SpriteLine) -> bool {
        let row = self.sprite_row(line, self.vram[table + sprite]);
        let x = usize::from(self.vram[table + 128 + sprite * 2]);
        let at = (self.mode4_pattern(sprite) + row * 4) & 0x3FFF;
        let pixels = planes(std::array::from_fn(|i| self.vram[at + i]));
        let left = if self.registers[0] & 8 != 0 {
            LEFT - 8
        } else {
            LEFT
        };
        place(out, left + x, pixels, self.zoom() != 0)
    }

    fn place_tms(&self, line: usize, table: usize, sprite: usize, out: &mut SpriteLine) -> bool {
        let entry = (table + sprite * 4) & 0x3FFF;
        let [y, x, _, color] = std::array::from_fn(|i| self.vram[entry + i]);
        let row = self.sprite_row(line, y);
        let left = if color & 0x80 != 0 { LEFT - 32 } else { LEFT } + usize::from(x);
        let pattern = self.tms_pattern(sprite);
        let large = self.sprite_height() == 16;
        // Bit 4 marks sprites of colour 0: invisible, but they collide.
        let color = color & 0xF | 0x10;
        let mut overlap = false;
        for half in 0..if large { 2 } else { 1 } {
            let bits = self.vram[(pattern + row + half * 16) & 0x3FFF];
            let pixels = spread(bits) * 0xF;
            let x = left + ((half * 8) << self.zoom());
            overlap |= place_colored(out, x, pixels, color, self.zoom() != 0);
        }
        overlap
    }
}

/// Doubles each of the first four pixels.
fn widen(pixels: u64) -> u64 {
    let bytes = pixels.to_le_bytes();
    u64::from_le_bytes(std::array::from_fn(|i| bytes[i / 2]))
}

fn place(out: &mut SpriteLine, x: usize, pixels: u64, zoom: bool) -> bool {
    if zoom {
        let left = place_eight(out, x, widen(pixels), opaque(widen(pixels)));
        let right = widen(pixels >> 32);
        return place_eight(out, x + 8, right, opaque(right)) | left;
    }
    place_eight(out, x, pixels, opaque(pixels))
}

fn place_colored(out: &mut SpriteLine, x: usize, pixels: u64, color: u8, zoom: bool) -> bool {
    if zoom {
        let (left, right) = (opaque(widen(pixels)), opaque(widen(pixels >> 32)));
        let first = place_eight(out, x, left & all(color), left);
        return place_eight(out, x + 8, right & all(color), right) | first;
    }
    let mask = opaque(pixels);
    place_eight(out, x, mask & all(color), mask)
}

/// Pixels that are there already stay. True if any of them is covered by the new ones
/// inside the picture.
#[inline]
fn place_eight(out: &mut SpriteLine, x: usize, pixels: u64, mask: u64) -> bool {
    let Some(target) = out.get_mut(x..x + 8) else {
        return false;
    };
    let mut old = [0; 8];
    old.copy_from_slice(target);
    let old = u64::from_le_bytes(old);
    let (visible, marked) = (opaque(old & all(0xF)), opaque(old >> 4 & all(0xF)));
    target.copy_from_slice(&(old | pixels & !visible).to_le_bytes());
    let both = ((visible | marked) & mask).to_le_bytes();
    both.iter()
        .enumerate()
        .any(|(i, &byte)| byte != 0 && (LEFT..LEFT + WIDTH).contains(&(x + i)))
}
