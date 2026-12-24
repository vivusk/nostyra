//! Lines on which rendering is on: the steps between the dots at which something happens,
//! and whole lines at once.

use crate::ppu::*;
use crate::ppu_line_cache::{tile_pixels, Drawn};
use crate::ppu_sprites::SpriteRow;

/// Dots of a line at which its parts begin.
const PICTURE_END: i32 = 257;
const SPRITE_FETCHES_END: i32 = 321;
const NEXT_LINE_END: i32 = 337;
/// Dots of the line before the picture in which `t` sets the vertical position.
const COPY_Y: std::ops::RangeInclusive<i32> = 280..=304;

impl Ppu {
    /// Does the dots from `pos` to `end`, all in the line at `line_start`.
    pub(crate) fn run_dots(&mut self, end: i32) {
        let line = self.picture_line();
        let mut dot = self.pos - self.line_start;
        let end = end - self.line_start;
        if dot < PICTURE_END {
            let whole = dot == 0 && end >= PICTURE_END;
            #[cfg(test)]
            let whole = whole && !self.only_dots;
            match self.line_v {
                Some(v) if whole => {
                    self.whole_line(line, v);
                    self.v = step_y(step_x(v, 34));
                }
                _ => {
                    self.rebuild_shifters();
                    self.picture_dots(line, dot.max(1), end.min(PICTURE_END));
                }
            }
            self.line_v = None;
            dot = end.min(PICTURE_END);
        }
        if dot >= end {
            return;
        }
        let next = line.map_or(0, |line| line + 1);
        if dot == PICTURE_END {
            self.v = copy_x(self.v, self.t);
            // No sprites on the first line: the line before it does not look for them.
            self.find_sprites(if line.is_some() { next } else { usize::MAX });
            if line.is_some() && !self.sprite_overflow {
                self.check_overflow(next, end);
            }
        }
        if dot < SPRITE_FETCHES_END {
            self.oam_address = 0;
            self.fetch_sprites(
                next,
                (end.min(SPRITE_FETCHES_END) - PICTURE_END) as usize / 8,
            );
            if line.is_none() && dot <= *COPY_Y.end() && end > *COPY_Y.start() {
                self.v = copy_y(self.v, self.t);
            }
        }
        if end <= SPRITE_FETCHES_END {
            return;
        }
        if dot <= SPRITE_FETCHES_END && end >= NEXT_LINE_END {
            self.line_v = Some(self.v);
            self.v = step_x(self.v, 2);
        } else if dot < NEXT_LINE_END {
            self.rebuild_shifters();
            let from = dot.max(SPRITE_FETCHES_END);
            self.next_line_dots(next as i32, from, end.min(NEXT_LINE_END));
        }
    }

    /// The overflow flag, at the end of a line's search for sprites or during it.
    fn check_overflow(&mut self, next: usize, end: i32) {
        if let Some(at) = self.overflow_on(next) {
            self.sprite_overflow |=
                (self.line_start..self.line_start + end.min(PICTURE_END)).contains(&at);
        }
    }

    fn whole_line(&mut self, line: Option<usize>, v: u16) {
        let Some(line) = line else {
            return;
        };
        if !self.source.simple() && !self.same_banks_all_along(v) {
            self.tile_line(line, v);
            return;
        }
        if self.sprites.zero && !self.sprite_hit {
            let shape = |x| self.background_shape(v, x);
            if let Some(x) = self.hit_column(self.sprites.slots[0], shape) {
                self.sprite_hit = true;
                self.next_hit = Some(self.hit_dot(x));
            }
        }
        if self.render {
            self.draw_line(line, v);
        }
    }

    /// When the flag goes up for a hit in this column of the line at `line_start`.
    #[inline(always)]
    pub(crate) fn hit_dot(&self, column: u8) -> i32 {
        self.line_start + i32::from(column) + 1
    }

    #[inline(always)]
    fn draw_line(&mut self, line: usize, v: u16) {
        let show_sprites = self.sprites.count > 0 && self.mask & SHOW_SPRITES != 0;
        let mut row = [0; WIDTH + 8];
        if show_sprites {
            self.merge_sprites(&mut row);
            if self.mask & SPRITES_LEFT == 0 {
                row[..8].fill(0);
            }
        }
        let lines = self.pixels.as_chunks_mut::<WIDTH>().0;
        let (Some(out), Some(drawn)) = (lines.get_mut(line), self.drawn.get_mut(line)) else {
            return;
        };
        let start = usize::from(v & 0x1F) * 8 + usize::from(self.fine_x);
        let mut places = [0; 2];
        if self.mask & SHOW_BACKGROUND != 0 {
            let bank = usize::from(self.control & BACKGROUND_TABLE) / 4;
            let banks = [0, 1, 2, 3].map(|i| self.chr[bank + i]);
            for (place, v) in places.iter_mut().zip([v, v ^ 0x400]) {
                *place = self.cache.prepare(&self.memory, &self.nametables, banks, v);
            }
            let new = Drawn {
                places,
                colored: places.map(|place| self.cache.colored(place)),
                start,
                left_shown: self.mask & BACKGROUND_LEFT != 0,
            };
            if !show_sprites && *drawn == Some(new) {
                return;
            }
            *drawn = (!show_sprites).then_some(new);
            let (left, right) = out.split_at_mut(WIDTH - start);
            left.copy_from_slice(&self.cache.get(places[0]).colors[start..]);
            right.copy_from_slice(&self.cache.get(places[1]).colors[..start]);
            if self.mask & BACKGROUND_LEFT == 0 {
                out[..8].fill(self.cache.color(0));
            }
        } else {
            *drawn = None;
            out.fill(self.cache.color(0));
        }
        if !show_sprites {
            return;
        }
        // The background's colour numbers, to tell where it is transparent.
        let mut background = [0; WIDTH + 8];
        if self.mask & SHOW_BACKGROUND != 0 {
            let [left, right] = places.map(|place| &self.cache.get(place).index);
            background[..WIDTH - start].copy_from_slice(&left[start..]);
            background[WIDTH - start..WIDTH].copy_from_slice(&right[..start]);
            if self.mask & BACKGROUND_LEFT == 0 {
                background[..8].fill(0);
            }
        }
        self.draw_sprites(line, &row, &background);
    }

    /// Puts merged sprites over a line whose background is drawn.
    #[inline(always)]
    fn draw_sprites(&mut self, line: usize, row: &SpriteRow, background: &[u8; WIDTH + 8]) {
        let colors = self.cache.sprite_colors();
        let out = &mut self.pixels[line * WIDTH..][..WIDTH];
        for sprite in &self.sprites.slots[..self.sprites.count] {
            let from = usize::from(sprite.x);
            let to = (from + 8).min(WIDTH);
            let pixels = row[from..to].iter().zip(&background[from..to]);
            for (out, (&sprite, &background)) in out[from..to].iter_mut().zip(pixels) {
                if sprite != 0 && (sprite & 0x20 == 0 || background == 0) {
                    *out = colors[usize::from(sprite & 0x1F)];
                }
            }
        }
    }

    /// A whole line on boards that have a say in every fetch, tile by tile.
    fn tile_line(&mut self, line: usize, v: u16) {
        /// The PPU fetches one more than it can show.
        const TILES: usize = 34;
        let zero = self.sprites.zero && !self.sprite_hit;
        if !self.render && !zero && !self.source.latched() {
            return;
        }
        let mut tiles = [0; TILES * 8];
        let mut at = v;
        for (column, pixels) in tiles.as_chunks_mut::<8>().0.iter_mut().enumerate() {
            let tile = self.fetch_tile(at, column as i32, line as i32);
            *pixels = tile_pixels(tile.low, tile.high, tile.palette).to_le_bytes();
            at = step_x(at, 1);
        }
        let shown = &tiles[usize::from(self.fine_x)..];
        if zero {
            let shape = |x: u8| {
                let pixels = &shown[usize::from(x)..][..8];
                pixels
                    .iter()
                    .fold(0, |bits, &pixel| bits << 1 | u8::from(pixel != 0))
            };
            if let Some(x) = self.hit_column(self.sprites.slots[0], shape) {
                self.sprite_hit = true;
                self.next_hit = Some(self.hit_dot(x));
            }
        }
        if !self.render {
            return;
        }
        self.drawn[line] = None;
        let mut background = [0; WIDTH + 8];
        if self.mask & SHOW_BACKGROUND != 0 {
            let left = if self.mask & BACKGROUND_LEFT != 0 {
                0
            } else {
                8
            };
            background[left..WIDTH].copy_from_slice(&shown[left..WIDTH]);
        }
        let out = &mut self.pixels[line * WIDTH..][..WIDTH];
        for (out, &index) in out.iter_mut().zip(&background) {
            *out = self.cache.color(index.into());
        }
        if self.sprites.count > 0 && self.mask & SHOW_SPRITES != 0 {
            let mut row = [0; WIDTH + 8];
            self.merge_sprites(&mut row);
            if self.mask & SPRITES_LEFT == 0 {
                row[..8].fill(0);
            }
            self.draw_sprites(line, &row, &background);
        }
    }
}
