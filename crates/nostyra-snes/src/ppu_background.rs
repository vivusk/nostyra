//! Tile background layers. Every pixel of the line is written, transparent ones too, so
//! the buffer needs no clearing.

use crate::ppu::{Background, Ppu};
use crate::ppu_line::{Pixels, Scratch, HALF_MARGIN, WIDTH};
use crate::ppu_reuse::{Sources, BLOCK_SHIFT};
use crate::ppu_tiles::tile_row;

/// What a layer's pixels get besides their colour, without and with the priority bit.
pub type Priorities = [u16; 2];

/// What the tiles of one background have in common.
pub struct TileSettings {
    priorities: Priorities,
    /// Mode 0 gives each background its own 32 colours.
    palette_base: u16,
    /// Hi-res modes: every tile is 16 pixels wide.
    wide: bool,
}

impl Ppu {
    /// Draws a background line and returns its 256 visible pixels, or `None` in hi-res modes,
    /// where `scratch.line` holds 512.
    pub fn draw_tiles<'a, const DEPTH: usize>(
        &self,
        index: usize,
        priorities: Priorities,
        scratch: &'a mut Scratch,
        screen_y: u16,
        sources: &mut Sources,
    ) -> Option<&'a Pixels> {
        let Scratch { line, tiles } = scratch;
        let bg = &self.backgrounds[index];
        let wide = matches!(self.mode, 5 | 6);
        let offsets_per_tile = matches!(self.mode, 2 | 4 | 6) && index < 2;
        let size = usize::from(self.mosaic_size);
        let mosaic = bg.mosaic && size > 1;
        let y = if mosaic {
            screen_y - (screen_y - 1) % size as u16
        } else {
            screen_y
        };
        let settings = TileSettings {
            priorities,
            palette_base: if self.mode == 0 {
                (index as u16) << 5
            } else {
                0
            },
            wide,
        };
        let map_y = bg.v_scroll.wrapping_add(y);
        let too_wide = bg.big_tiles && bg.map_size & 1 != 0;
        if !(wide || offsets_per_tile || too_wide) {
            let (pixels, x) = self.tile_line::<DEPTH>(tiles, index, &settings, map_y, sources);
            let (before, from_x) = pixels.split_at(x);
            if let (Some(visible), false) = (from_x.first_chunk(), mosaic) {
                return Some(visible);
            }
            let first = from_x.len().min(WIDTH);
            let target = &mut line.pixels[HALF_MARGIN..HALF_MARGIN + WIDTH];
            target[..first].copy_from_slice(&from_x[..first]);
            target[first..].copy_from_slice(&before[..WIDTH - first]);
        } else {
            let h_scroll = if wide { bg.h_scroll << 1 } else { bg.h_scroll };
            let fine = usize::from(h_scroll & 7);
            let columns = if wide { 65 } else { 33 };
            for column in 0..columns {
                let mut x = (h_scroll & !7).wrapping_add(column * 8);
                let mut tile_y = map_y;
                if offsets_per_tile && column > 0 {
                    (x, tile_y) = self.offset_tile(index, column, x, y, tile_y, sources);
                }
                let tile = self.tile_pixels::<DEPTH>(bg, &settings, x, tile_y, sources);
                let start = HALF_MARGIN + usize::from(column) * 8 - fine;
                line.pixels[start..start + 8].copy_from_slice(&tile);
            }
        }
        if mosaic {
            line.apply_mosaic(size << usize::from(wide), WIDTH << usize::from(wide));
        }
        (!wide).then(|| line.visible())
    }

    /// The eight pixels of a background from (`x`, `y`) on; `x` is a multiple of 8.
    #[inline(always)]
    pub fn tile_pixels<const DEPTH: usize>(
        &self,
        bg: &Background,
        settings: &TileSettings,
        x: u16,
        y: u16,
        used: &mut Sources,
    ) -> [u16; 8] {
        let entry = self.map_entry(bg, x, y, settings.wide, used);
        let (h_flip, v_flip) = (entry & 0x4000 != 0, entry & 0x8000 != 0);
        let mut tile = entry & 0x3FF;
        if (bg.big_tiles || settings.wide) && (x & 8 != 0) != h_flip {
            tile += 1;
        }
        if bg.big_tiles && (y & 8 != 0) != v_flip {
            tile += 16;
        }
        let row = if v_flip { !y & 7 } else { y & 7 };
        let at = bg
            .tile_base
            .wrapping_add((tile & 0x3FF).wrapping_mul((DEPTH * 8) as u16))
            .wrapping_add(row * 2);
        let palette = match DEPTH {
            2 => settings.palette_base + (entry >> 10 & 7) * 4,
            4 => (entry >> 10 & 7) * 16,
            _ => 0,
        };
        used.blocks |= 1 << (at >> BLOCK_SHIFT);
        used.palettes |= if DEPTH == 8 {
            0xFFFF
        } else {
            1 << (palette >> 4)
        };
        let base = settings.priorities[usize::from(entry >> 13 & 1)] | palette;
        tile_row::<DEPTH>(&self.vram, at, h_flip)
            .to_le_bytes()
            .map(|color| {
                if color == 0 {
                    0
                } else {
                    u16::from(color) + base
                }
            })
    }

    /// Reads the tilemap entry covering background pixel (`x`, `y`).
    #[inline(always)]
    fn map_entry(&self, bg: &Background, x: u16, y: u16, wide: bool, used: &mut Sources) -> u16 {
        let x_shift = if bg.big_tiles || wide { 4 } else { 3 };
        let y_shift = if bg.big_tiles { 4 } else { 3 };
        let (tile_x, tile_y) = (x >> x_shift, y >> y_shift);
        let mut at = bg
            .map_base
            .wrapping_add((tile_y & 31) << 6 | (tile_x & 31) << 1);
        if bg.map_size & 1 != 0 && tile_x & 32 != 0 {
            at = at.wrapping_add(0x800);
        }
        if bg.map_size & 2 != 0 && tile_y & 32 != 0 {
            at = at.wrapping_add(if bg.map_size & 1 != 0 { 0x1000 } else { 0x800 });
        }
        used.blocks |= 1 << (at >> BLOCK_SHIFT);
        u16::from_le_bytes([
            self.vram[usize::from(at)],
            self.vram[usize::from(at.wrapping_add(1))],
        ])
    }

    /// Modes 2, 4 and 6: BG3's map replaces the scroll of single tile columns.
    fn offset_tile(
        &self,
        index: usize,
        column: u16,
        x: u16,
        y: u16,
        tile_y: u16,
        used: &mut Sources,
    ) -> (u16, u16) {
        let table = &self.backgrounds[2];
        let table_x = (table.h_scroll & !7).wrapping_add((column - 1) * 8);
        let valid = 0x2000u16 << index;
        let horizontal = self.map_entry(table, table_x, table.v_scroll, false, used);
        let screen_x = column * 8;
        let replaced = |entry: u16| (entry & 0x3F8).wrapping_add(screen_x);
        if self.mode == 4 {
            // One entry; its top bit picks the direction.
            return match (horizontal & valid != 0, horizontal & 0x8000 != 0) {
                (false, _) => (x, tile_y),
                (true, false) => (replaced(horizontal), tile_y),
                (true, true) => (x, (horizontal & 0x3FF).wrapping_add(y)),
            };
        }
        let vertical = self.map_entry(table, table_x, table.v_scroll.wrapping_add(8), false, used);
        (
            if horizontal & valid != 0 {
                replaced(horizontal)
            } else {
                x
            },
            if vertical & valid != 0 {
                (vertical & 0x3FF).wrapping_add(y)
            } else {
                tile_y
            },
        )
    }
}
