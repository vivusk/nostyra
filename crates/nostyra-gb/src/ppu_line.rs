//! Draws lines, eight pixels at a time.
//!
//! While a line is put together, a pixel is one byte: colour (bits 0-1), palette (2-4),
//! sprite (5), "behind the background" (6, sprites) or "in front of sprites" (7,
//! background). The lower six bits are the index into the table of finished colours.

use crate::ppu::{
    Ppu, BACKGROUND_MAP, BACKGROUND_ON, BLANK, HEIGHT, LOW_TILES, SPRITES_ON, TALL_SPRITES,
    VRAM_BANK, WIDTH, WINDOW_MAP, WINDOW_ON,
};
use crate::ppu_timing::DRAW;

/// Room for a tile that sticks out on either side.
const MARGIN: usize = 8;
type Row = [u8; WIDTH + 4 * MARGIN];

/// The lowest bit of each byte.
const ONES: u64 = 0x0101_0101_0101_0101;
/// Clocks from the start of drawing until the first pixel is out.
const FIRST_PIXEL: u64 = 12;

/// Spreads the bits of a byte over eight bytes, leftmost pixel first in memory.
const fn spread(mirrored: bool) -> [u64; 256] {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut pixel = 0;
        while pixel < 8 {
            let bit = if mirrored { pixel } else { 7 - pixel };
            table[byte] |= ((byte as u64 >> bit) & 1) << (8 * pixel);
            pixel += 1;
        }
        byte += 1;
    }
    table
}

static SPREAD: [u64; 256] = spread(false);
static MIRRORED: [u64; 256] = spread(true);

/// 0xFF in every byte whose lowest bit is set; the other bits must be clear.
#[inline(always)]
fn mask(bits: u64) -> u64 {
    bits.wrapping_mul(0xFF)
}

#[inline(always)]
fn load(row: &Row, at: usize) -> u64 {
    row.get(at..at + 8)
        .and_then(|bytes| bytes.try_into().ok())
        .map_or(0, u64::from_le_bytes)
}

#[inline(always)]
fn store(row: &mut Row, at: usize, pixels: u64) {
    if let Some(bytes) = row.get_mut(at..at + 8) {
        bytes.copy_from_slice(&pixels.to_le_bytes());
    }
}

impl Ppu {
    /// Draws everything the beam has passed at `clock`.
    pub fn catch_up(&mut self, clock: u64) {
        if !self.is_on() || usize::from(self.next_line) >= HEIGHT && self.beam.line >= 144 {
            // Nothing left to draw; the beam may have to move on to the next frame.
            if self.is_on() {
                self.advance(clock);
            }
            return;
        }
        let dot = self.advance(clock);
        let line = self.beam.line;
        self.complete_lines(line);
        if usize::from(line) >= HEIGHT || self.next_line != line {
            return;
        }
        let first = DRAW + FIRST_PIXEL + u64::from(self.scx & 7);
        if dot > first {
            let x = (dot - first).min(WIDTH as u64) as u8;
            if x > self.next_x {
                self.draw_part(line, x);
            }
        }
    }

    /// Finishes all lines before `end`.
    pub fn complete_lines(&mut self, end: u8) {
        let end = end.min(HEIGHT as u8);
        if !self.drawing && self.next_x == 0 && self.lcdc & WINDOW_ON == 0 {
            // Without a picture only the window's trigger is left to look at.
            if self.next_line < end {
                self.window_reached |= (self.next_line..end).contains(&self.wy);
                self.next_line = end;
            }
            return;
        }
        while self.next_line < end {
            self.draw_part(self.next_line, WIDTH as u8);
        }
    }

    /// Draws the current line up to `end` with the present settings.
    fn draw_part(&mut self, line: u8, end: u8) {
        let start = self.next_x;
        if start == 0 {
            self.window_reached |= self.wy == line;
        }
        let has_window = self.window_reached
            && self.lcdc & WINDOW_ON != 0
            && self.wx <= 166
            && (self.color || self.lcdc & BACKGROUND_ON != 0);
        if self.drawing && !self.warming_up {
            self.draw_pixels(line, start.into(), end.into(), has_window);
        }
        self.window_seen |= has_window;
        self.next_x = end;
        if usize::from(end) == WIDTH {
            self.window_line += u8::from(self.window_seen);
            self.window_seen = false;
            (self.next_line, self.next_x) = (line + 1, 0);
        }
    }

    fn draw_pixels(&mut self, line: u8, start: usize, end: usize, has_window: bool) {
        let at = usize::from(line);
        if (start, end) == (0, WIDTH) {
            let settings = self.line_settings(at, has_window);
            if !self.drawn.needs(at, settings) {
                return;
            }
        } else {
            self.drawn.forget(at);
        }
        let mut row: Row = [0; WIDTH + 4 * MARGIN];
        self.draw_background(line, has_window, &mut row);
        if self.lcdc & SPRITES_ON != 0 {
            self.draw_sprites(line, &mut row);
        }
        let target = &mut self.pixels[at * WIDTH..][start..end];
        for (pixel, code) in target.iter_mut().zip(&row[MARGIN + start..]) {
            *pixel = self.rgb[usize::from(code & 63)];
        }
    }

    fn draw_background(&self, line: u8, has_window: bool, row: &mut Row) {
        if !self.color && self.lcdc & BACKGROUND_ON == 0 {
            row.fill(BLANK);
            return;
        }
        let window_x = usize::from(self.wx) + MARGIN - 7;
        let fine = usize::from(self.scx & 7);
        let covered = if has_window { window_x } else { MARGIN + WIDTH };
        self.draw_tiles(
            self.lcdc & BACKGROUND_MAP != 0,
            line.wrapping_add(self.scy),
            self.scx >> 3,
            MARGIN - fine..covered,
            row,
        );
        if has_window {
            self.draw_tiles(
                self.lcdc & WINDOW_MAP != 0,
                self.window_line,
                0,
                window_x..MARGIN + WIDTH,
                row,
            );
        }
    }

    /// Fills `range` of a row with the tiles of map line `y`, from `column` on.
    #[inline(always)]
    fn draw_tiles(
        &self,
        upper_map: bool,
        y: u8,
        column: u8,
        range: std::ops::Range<usize>,
        row: &mut Row,
    ) {
        let map = 0x1800 + usize::from(upper_map) * 0x400 + usize::from(y >> 3) * 32;
        let (tiles, _) = self.vram.split_at(2 * VRAM_BANK);
        let fine = usize::from(y & 7);
        for (i, at) in range.step_by(8).enumerate() {
            let cell = map + (usize::from(column) + i) % 32;
            let tile = tiles[cell];
            // Tiles count from 0x8000, or both ways from 0x9000.
            let tile = if self.lcdc & LOW_TILES != 0 || tile >= 128 {
                usize::from(tile)
            } else {
                usize::from(tile) + 256
            };
            let pixels = if self.color {
                let flags = tiles[VRAM_BANK + cell];
                let fine = if flags & 0x40 != 0 { 7 - fine } else { fine };
                let bank = usize::from(flags >> 3 & 1) * VRAM_BANK;
                let colors = self.tile_row(bank + 16 * tile + 2 * fine, flags & 0x20 != 0);
                colors | u64::from((flags & 7) << 2 | flags & 0x80) * ONES
            } else {
                self.tile_row(16 * tile + 2 * fine, false)
            };
            store(row, at, pixels);
        }
    }

    /// The colours of eight pixels, one per byte.
    #[inline(always)]
    fn tile_row(&self, at: usize, mirrored: bool) -> u64 {
        let table = if mirrored { &MIRRORED } else { &SPREAD };
        let at = at & (2 * VRAM_BANK - 2);
        let (low, high) = (self.vram[at], self.vram[at + 1]);
        table[usize::from(low)] | table[usize::from(high)] << 1
    }

    fn draw_sprites(&mut self, line: u8, row: &mut Row) {
        let mut buffer = [0; 10];
        let found = self.sprites_on(line, self.left_wins, &mut buffer);
        if found.is_empty() {
            return;
        }
        let tall = self.lcdc & TALL_SPRITES != 0;
        let mut sprites: Row = [0; WIDTH + 4 * MARGIN];
        for &index in found {
            let sprite = self.sprite(index);
            // Sprite positions count from eight pixels left of the screen, like the row.
            let x = usize::from(sprite.x);
            if x == 0 || x >= WIDTH + MARGIN {
                continue;
            }
            let height = if tall { 16 } else { 8 };
            let mut y = line.wrapping_add(16).wrapping_sub(sprite.y) & (height - 1);
            if sprite.flags & 0x40 != 0 {
                y = height - 1 - y;
            }
            let tile = if tall {
                sprite.tile & 0xFE
            } else {
                sprite.tile
            };
            let (bank, palette) = if self.color {
                (
                    usize::from(sprite.flags >> 3 & 1) * VRAM_BANK,
                    sprite.flags & 7,
                )
            } else {
                (0, sprite.flags >> 4 & 1)
            };
            let at = bank + 16 * usize::from(tile) + 2 * usize::from(y);
            let colors = self.tile_row(at, sprite.flags & 0x20 != 0);
            let code = 0x20 | palette << 2 | sprite.flags >> 7 << 6;
            let opaque = mask((colors | colors >> 1) & ONES);
            let pixels = (colors | u64::from(code) * ONES) & opaque;
            let taken = load(&sprites, x);
            store(&mut sprites, x, taken | pixels & !mask(taken >> 5 & ONES));
        }
        // On the Color, switching the "background" off lets sprites pass in front of all.
        let background_counts = if self.lcdc & BACKGROUND_ON != 0 {
            ONES
        } else {
            0
        };
        for at in (MARGIN..MARGIN + WIDTH).step_by(8) {
            let sprite = load(&sprites, at);
            if sprite == 0 {
                continue;
            }
            let back = load(row, at);
            let opaque = (back | back >> 1) & background_counts;
            let hidden = (sprite >> 6 | back >> 7) & opaque;
            let shown = mask(sprite >> 5 & ONES & !hidden);
            store(row, at, back & !shown | sprite & shown);
        }
    }
}
