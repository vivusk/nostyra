//! Sprite evaluation and drawing with the hardware's per-line limits.

use crate::ppu::{Ppu, OBJ};
use crate::ppu_line::{priority, LayerLine, HALF_MARGIN, TAKES_MATH};
use crate::ppu_reuse::{Sources, BLOCK_SHIFT};
use crate::ppu_tiles::tile_row;

const MAX_SPRITES: usize = 32;
const MAX_TILES: usize = 34;
/// Width and height for each size setting: small, then large.
const SIZES: [[(u16, u16); 2]; 8] = [
    [(8, 8), (16, 16)],
    [(8, 8), (32, 32)],
    [(8, 8), (64, 64)],
    [(16, 16), (32, 32)],
    [(16, 16), (64, 64)],
    [(32, 32), (64, 64)],
    [(16, 32), (32, 64)],
    [(16, 32), (32, 32)],
];
const RANGE_OVER: u8 = 0x40;
const TIME_OVER: u8 = 0x80;
/// Sprite palettes 4-7 take part in colour math, 0-3 never do.
const MATH_PALETTES: u8 = 4;

/// Top line and height of every sprite, rebuilt only after OAM or size changes, so a line
/// finds its sprites with one vectorisable pass.
pub struct SpriteRows {
    pub stale: bool,
    /// Sprite memory and size settings the rows below were made from.
    oam: [u8; 544],
    sizes: (u8, bool),
    tops: [u8; 128],
    heights: [u8; 128],
}

impl Default for SpriteRows {
    fn default() -> Self {
        Self {
            stale: true,
            oam: [0; 544],
            sizes: (0, false),
            tops: [0; 128],
            heights: [0; 128],
        }
    }
}

struct Sprite {
    x: i16,
    row: u16,
    width: u16,
    height: u16,
    tile: u16,
    attributes: u8,
}

impl Ppu {
    fn sprite(&self, index: usize, line: u16) -> Option<Sprite> {
        let [x, y, tile, attributes] = std::array::from_fn(|i| self.oam[index * 4 + i]);
        let extra = self.oam[512 + index / 4] >> (index % 4 * 2);
        let (width, height) = SIZES[usize::from(self.obj_select >> 5)][usize::from(extra >> 1 & 1)];
        let interlaced = self.display_settings & 2 != 0;
        let shown_height = if interlaced { height / 2 } else { height };
        let row = (line - 1).wrapping_sub(u16::from(y)) & 0xFF;
        if row >= shown_height {
            return None;
        }
        let x = i16::from(x) - i16::from(extra & 1) * 256;
        // X = -256 counts as on screen, a known hardware oddity.
        if x > -256 && x + width as i16 <= 0 {
            return None;
        }
        let row = if interlaced {
            row * 2 + u16::from(self.odd_field)
        } else {
            row
        };
        Some(Sprite {
            x,
            row,
            width,
            height,
            tile: u16::from(tile),
            attributes,
        })
    }

    /// Finds out again where the sprites are, and which lines see other ones than before.
    pub fn refresh_sprite_rows(&mut self) {
        if !std::mem::take(&mut self.sprite_rows.stale) {
            return;
        }
        let interlaced = self.display_settings & 2 != 0;
        let sizes = (self.obj_select >> 5, interlaced);
        let resized = std::mem::replace(&mut self.sprite_rows.sizes, sizes) != sizes;
        if resized {
            self.drawn.all_sprites_changed();
        }
        for index in 0..128 {
            let extra = |oam: &[u8; 544]| oam[512 + index / 4] >> (index % 4 * 2) & 3;
            let height = SIZES[usize::from(sizes.0)][usize::from(extra(&self.oam) >> 1)].1 as u8;
            let height = if interlaced { height / 2 } else { height };
            let rows = &mut self.sprite_rows;
            let at = index * 4..index * 4 + 4;
            let changed =
                self.oam[at.clone()] != rows.oam[at] || extra(&self.oam) != extra(&rows.oam);
            let old = (rows.tops[index], rows.heights[index]);
            (rows.tops[index], rows.heights[index]) = (self.oam[index * 4 + 1], height);
            if changed && !resized {
                self.drawn.sprites_changed(old.0, old.1);
                self.drawn.sprites_changed(self.oam[index * 4 + 1], height);
            }
        }
        self.sprite_rows.oam = self.oam;
    }

    /// Which sprites touch the current line, one byte each.
    fn sprites_on_line(&self) -> [u8; 128] {
        let row = (self.line - 1) as u8;
        let mut hits = [0; 128];
        let sprites = self.sprite_rows.tops.iter().zip(&self.sprite_rows.heights);
        for (hit, (&top, &height)) in hits.iter_mut().zip(sprites) {
            *hit = u8::from(row.wrapping_sub(top) < height);
        }
        hits
    }

    /// Draws the sprite line into a cleared buffer; false if it stayed empty.
    pub fn draw_sprites(&mut self, line: &mut LayerLine, sources: &mut Sources) -> bool {
        let hits = self.sprites_on_line();
        if hits == [0; 128] {
            return false;
        }
        line.clear();
        let first = if self.oam_rotate {
            usize::from(self.oam_reload >> 1 & 0x7F)
        } else {
            0
        };
        let mut found = [0u8; MAX_SPRITES];
        let mut count = 0;
        for i in 0..128 {
            let index = (first + i) & 127;
            if hits[index] == 0 || self.sprite(index, self.line).is_none() {
                continue;
            }
            if count == MAX_SPRITES {
                self.sprite_overflow |= RANGE_OVER;
                break;
            }
            found[count] = index as u8;
            count += 1;
        }
        // Tiles are fetched last sprite first, so the limit drops the front sprites, and
        // drawing in the same order leaves the front sprites on top.
        let mut tiles = 0;
        for &index in found[..count].iter().rev() {
            let Some(sprite) = self.sprite(usize::from(index), self.line) else {
                continue;
            };
            let palette = sprite.attributes >> 1 & 7;
            let math = palette >= MATH_PALETTES && self.math_layers >> OBJ & 1 != 0;
            // Colours 128-255, between the priorities of the backgrounds.
            let base = priority(u16::from(sprite.attributes >> 4 & 3) * 3 + 3)
                | if math { TAKES_MATH } else { 0 }
                | 128
                | u16::from(palette) << 4;
            for column in 0..sprite.width / 8 {
                let x = sprite.x + (column * 8) as i16;
                if x <= -8 && sprite.x != -256 || x >= 256 {
                    continue;
                }
                if tiles == MAX_TILES {
                    self.sprite_overflow |= TIME_OVER;
                    return true;
                }
                tiles += 1;
                if x > -8 {
                    self.draw_sprite_tile(&sprite, column, x, base, line, sources);
                }
            }
        }
        true
    }

    fn draw_sprite_tile(
        &self,
        sprite: &Sprite,
        column: u16,
        x: i16,
        base: u16,
        line: &mut LayerLine,
        sources: &mut Sources,
    ) {
        let (h_flip, v_flip) = (sprite.attributes & 0x40 != 0, sprite.attributes & 0x80 != 0);
        let column = if h_flip {
            sprite.width / 8 - 1 - column
        } else {
            column
        };
        let row = match (v_flip, sprite.width == sprite.height) {
            (false, _) => sprite.row,
            (true, true) => sprite.height - 1 - sprite.row,
            // Tall sprites flip each square half on its own.
            (true, false) => sprite.row ^ (sprite.width - 1),
        };
        // Tile numbers wrap inside a 16×16 block of tiles.
        let tile = sprite.tile.wrapping_add(row / 8 * 16) & 0xF0 | (sprite.tile + column) & 0xF;
        let mut tiles = u16::from(self.obj_select & 7) << 14;
        if sprite.attributes & 1 != 0 {
            tiles = tiles.wrapping_add((u16::from(self.obj_select >> 3 & 3) + 1) << 13);
        }
        let at = tiles.wrapping_add(tile * 32).wrapping_add(row % 8 * 2);
        sources.palettes |= 0x100 << (sprite.attributes >> 1 & 7);
        sources.blocks |= 1 << (at >> BLOCK_SHIFT);
        let pixels = tile_row::<4>(&self.vram, at, h_flip);
        if pixels == 0 {
            return;
        }
        let start = (HALF_MARGIN as i16 + x) as usize;
        let colors = pixels.to_le_bytes();
        for (pixel, color) in line.pixels[start..start + 8].iter_mut().zip(colors) {
            if color != 0 {
                *pixel = u16::from(color) | base;
            }
        }
    }
}
