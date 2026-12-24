//! Lines dot by dot, for when something changes in the middle of one.

use crate::ppu::*;
use crate::ppu_tile_source::Source;

impl Source {
    /// Tiles come from the banks and nothing notices.
    #[inline(always)]
    pub fn simple(&self) -> bool {
        matches!(self, Self::Plain)
    }
}

impl Ppu {
    /// The first two tiles of a line are fetched at the end of the line before. If that was
    /// done in one step, the shift registers are still to be filled.
    pub(crate) fn rebuild_shifters(&mut self) {
        let Some(v) = self.line_v.take() else {
            return;
        };
        let after = std::mem::replace(&mut self.v, v);
        // Called at the start of the line or, for the next line, right after the fetches.
        let started = self.pos - self.line_start < 257;
        let line = (self.line_start - self.pre_render) / LINE - i32::from(started);
        self.next_line_dots(line, 321, 337);
        self.v = after;
    }

    pub(crate) fn next_line_dots(&mut self, line: i32, from: i32, to: i32) {
        for dot in from..to {
            self.shift();
            self.fetch(dot, (dot - 321) / 8, line);
        }
    }

    pub(crate) fn picture_dots(&mut self, line: Option<usize>, from: i32, to: i32) {
        if !self.sprites.merged {
            let mut row = [0; WIDTH + 8];
            self.merge_sprites(&mut row);
            (self.sprites.row, self.sprites.merged) = (row, true);
        }
        if let Some(drawn) = line.filter(|_| self.render) {
            self.drawn[drawn] = None;
        }
        let number = line.map_or(-1, |line| line as i32);
        for dot in from..to {
            if let Some(line) = line {
                self.dot(line, dot as usize - 1);
            }
            self.shift();
            self.fetch(dot, (dot - 1) / 8 + 2, number);
            if dot == 256 {
                self.v = step_y(self.v);
            }
        }
    }

    #[inline(always)]
    fn dot(&mut self, line: usize, x: usize) {
        let mut background = 0;
        if self.mask & SHOW_BACKGROUND != 0 && (x >= 8 || self.mask & BACKGROUND_LEFT != 0) {
            let bit = 15 - self.fine_x;
            let shifters = &self.shifters;
            let take = |plane: u16| (plane >> bit & 1) as u8;
            background = take(shifters.low) | take(shifters.high) << 1;
            if background != 0 {
                background |= take(shifters.palette_low) << 2 | take(shifters.palette_high) << 3;
            }
        }
        let mut sprite = self.sprites.row[x];
        if self.mask & SHOW_SPRITES == 0 || x < 8 && self.mask & SPRITES_LEFT == 0 {
            sprite = 0;
        }
        if sprite & 0x40 != 0 && background != 0 && x != 255 && !self.sprite_hit {
            self.sprite_hit = true;
            self.next_hit = Some(self.hit_dot(x as u8));
        }
        if self.render {
            let in_front = sprite != 0 && (sprite & 0x20 == 0 || background == 0);
            let entry = if in_front { sprite & 0x1F } else { background };
            self.pixels[line * WIDTH + x] = self.cache.color(entry.into());
        }
    }

    #[inline(always)]
    fn shift(&mut self) {
        let shifters = &mut self.shifters;
        shifters.low <<= 1;
        shifters.high <<= 1;
        shifters.palette_low <<= 1;
        shifters.palette_high <<= 1;
    }

    /// Every eight dots a tile: its number, palette and two planes take two dots each.
    #[inline(always)]
    fn fetch(&mut self, dot: i32, column: i32, line: i32) {
        let v = self.v;
        if !self.source.simple() {
            if dot % 8 == 0 {
                let tile = self.fetch_tile(v, column, line);
                self.load_tile(tile.low, tile.high, tile.palette);
            }
            return;
        }
        let table = u16::from(self.control & BACKGROUND_TABLE) << 8;
        let pattern = table | u16::from(self.shifters.tile) << 4 | v >> 12;
        match dot % 8 {
            2 => self.shifters.tile = self.byte(self.offset(0x2000 | v & 0xFFF)),
            4 => {
                let at = 0x23C0 | v & 0xC00 | v >> 4 & 0x38 | v >> 2 & 7;
                let attribute = self.byte(self.offset(at));
                self.shifters.attribute = attribute >> (v >> 4 & 4 | v & 2) & 3;
            }
            6 => self.shifters.pattern_low = self.byte(self.offset(pattern)),
            0 => {
                let high = self.byte(self.offset(pattern | 8));
                self.load_tile(self.shifters.pattern_low, high, self.shifters.attribute);
            }
            _ => {}
        }
    }

    fn load_tile(&mut self, low: u8, high: u8, palette: u8) {
        let shifters = &mut self.shifters;
        shifters.low |= u16::from(low);
        shifters.high |= u16::from(high);
        shifters.palette_low |= if palette & 1 != 0 { 0xFF } else { 0 };
        shifters.palette_high |= if palette & 2 != 0 { 0xFF } else { 0 };
        self.v = step_x(self.v, 1);
    }
}
