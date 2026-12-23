//! Tile background layers. Every pixel of the line is written, transparent ones too, so
//! the buffer needs no clearing.

use crate::ppu::{Background, Ppu};
use crate::ppu_line::{LayerLine, HALF_MARGIN};
use crate::ppu_tiles::{opaque_mask, tile_row};

/// Priority values of a layer's tiles without and with the priority bit.
pub type Priorities = [u8; 2];

const ONES: u64 = 0x0101_0101_0101_0101;

impl Ppu {
    /// Draws a background line. In hi-res modes `line` is 512 pixels wide.
    pub fn draw_background(
        &self,
        index: usize,
        depth: usize,
        priorities: Priorities,
        line: &mut LayerLine,
        y: u16,
    ) {
        match depth {
            2 => self.draw_tiles::<2>(index, priorities, line, y),
            4 => self.draw_tiles::<4>(index, priorities, line, y),
            _ => self.draw_tiles::<8>(index, priorities, line, y),
        }
    }

    fn draw_tiles<const DEPTH: usize>(
        &self,
        index: usize,
        priorities: Priorities,
        line: &mut LayerLine,
        screen_y: u16,
    ) {
        let bg = &self.backgrounds[index];
        let wide = matches!(self.mode, 5 | 6);
        let offsets_per_tile = matches!(self.mode, 2 | 4 | 6) && index < 2;
        let size = u16::from(self.mosaic_size);
        let y = if bg.mosaic {
            screen_y - (screen_y - 1) % size
        } else {
            screen_y
        };
        let h_scroll = if wide { bg.h_scroll << 1 } else { bg.h_scroll };
        let tile_bytes = (DEPTH * 8) as u16;
        // Mode 0 gives each background its own 32 colours.
        let palette_base = if self.mode == 0 {
            (index as u8) << 5
        } else {
            0
        };
        let fine = usize::from(h_scroll & 7);
        let columns = if wide { 65 } else { 33 };
        for column in 0..columns {
            let mut x = (h_scroll & !7).wrapping_add(column * 8);
            let mut tile_y = bg.v_scroll.wrapping_add(y);
            if offsets_per_tile && column > 0 {
                (x, tile_y) = self.offset_tile(index, column, x, y, tile_y);
            }
            let entry = self.map_entry(bg, x, tile_y, wide);
            let (h_flip, v_flip) = (entry & 0x4000 != 0, entry & 0x8000 != 0);
            let mut tile = entry & 0x3FF;
            if (bg.big_tiles || wide) && (x & 8 != 0) != h_flip {
                tile += 1;
            }
            if bg.big_tiles && (tile_y & 8 != 0) != v_flip {
                tile += 16;
            }
            let row = if v_flip { !tile_y & 7 } else { tile_y & 7 };
            let at = bg
                .tile_base
                .wrapping_add((tile & 0x3FF).wrapping_mul(tile_bytes))
                .wrapping_add(row * 2);
            let pixels = tile_row::<DEPTH>(&self.vram, at, h_flip);
            let palette = match DEPTH {
                2 => palette_base + ((entry >> 10 & 7) as u8) * 4,
                4 => ((entry >> 10 & 7) as u8) * 16,
                _ => 0,
            };
            let mask = opaque_mask(pixels);
            let priority = priorities[usize::from(entry >> 13 & 1)];
            let start = HALF_MARGIN + usize::from(column) * 8 - fine;
            line.colors[start..start + 8]
                .copy_from_slice(&(pixels + ((ONES * u64::from(palette)) & mask)).to_le_bytes());
            line.depths[start..start + 8]
                .copy_from_slice(&((ONES * u64::from(priority)) & mask).to_le_bytes());
        }
        if bg.mosaic && size > 1 {
            line.apply_mosaic(
                usize::from(size) << usize::from(wide),
                256 << usize::from(wide),
            );
        }
    }

    /// Reads the tilemap entry covering background pixel (`x`, `y`).
    #[inline(always)]
    fn map_entry(&self, bg: &Background, x: u16, y: u16, wide: bool) -> u16 {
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
        u16::from_le_bytes([
            self.vram[usize::from(at)],
            self.vram[usize::from(at.wrapping_add(1))],
        ])
    }

    /// Modes 2, 4 and 6: BG3's map replaces the scroll of single tile columns.
    fn offset_tile(&self, index: usize, column: u16, x: u16, y: u16, tile_y: u16) -> (u16, u16) {
        let table = &self.backgrounds[2];
        let table_x = (table.h_scroll & !7).wrapping_add((column - 1) * 8);
        let valid = 0x2000u16 << index;
        let horizontal = self.map_entry(table, table_x, table.v_scroll, false);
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
        let vertical = self.map_entry(table, table_x, table.v_scroll.wrapping_add(8), false);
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
