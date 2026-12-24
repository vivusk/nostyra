//! Which sprites are on which line, worked out once until sprites change.

use crate::ppu::{Ppu, HEIGHT, TALL_SPRITES};

/// The chip finds at most this many on a line.
const PER_LINE: usize = 10;

pub struct SpriteRows {
    /// Sprites or their size changed.
    pub stale: bool,
    counts: [u8; HEIGHT],
    rows: [[u8; PER_LINE]; HEIGHT],
    /// Fingerprint of all sprites on each line.
    pub prints: [u64; HEIGHT],
    /// How long each line's sprites hold up drawing, or `UNKNOWN`, for this fine scroll.
    delays: [u8; HEIGHT],
    delays_scroll: u8,
}

const UNKNOWN: u8 = 255;

impl Default for SpriteRows {
    fn default() -> Self {
        Self {
            stale: true,
            counts: [0; HEIGHT],
            rows: [[0; PER_LINE]; HEIGHT],
            prints: [0; HEIGHT],
            delays: [UNKNOWN; HEIGHT],
            delays_scroll: 0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Sprite {
    pub y: u8,
    pub x: u8,
    pub tile: u8,
    pub flags: u8,
}

impl Ppu {
    pub fn sprite(&self, index: u8) -> Sprite {
        let at = usize::from(index % 40) * 4;
        Sprite {
            y: self.oam[at],
            x: self.oam[at + 1],
            tile: self.oam[at + 2],
            flags: self.oam[at + 3],
        }
    }

    pub fn refresh_sprites(&mut self) {
        if !self.sprites.stale {
            return;
        }
        self.sprites.stale = false;
        self.sprites.counts.fill(0);
        self.sprites.prints.fill(0);
        self.sprites.delays.fill(UNKNOWN);
        let height = if self.lcdc & TALL_SPRITES != 0 { 16 } else { 8 };
        for index in 0..40 {
            let sprite = self.sprite(index);
            let top = i32::from(sprite.y) - 16;
            let first = top.max(0) as usize;
            let end = (top + height).clamp(0, HEIGHT as i32) as usize;
            let bytes = [sprite.y, sprite.x, sprite.tile, sprite.flags];
            let print = u64::from(u32::from_le_bytes(bytes)) | 1 << 32;
            for line in first..end {
                let count = &mut self.sprites.counts[line];
                if let Some(slot) = self.sprites.rows[line].get_mut(usize::from(*count)) {
                    *slot = index;
                    *count += 1;
                    let mixed =
                        (self.sprites.prints[line] ^ print).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                    self.sprites.prints[line] = mixed ^ mixed >> 29;
                }
            }
        }
    }

    /// Sprites on a line in the order they win: from the left on the Game Boy, else as
    /// listed. `buffer` holds the result.
    pub fn sprites_on<'a>(
        &mut self,
        line: u8,
        by_position: bool,
        buffer: &'a mut [u8; PER_LINE],
    ) -> &'a [u8] {
        self.refresh_sprites();
        let line = usize::from(line);
        *buffer = self.sprites.rows[line];
        let found = &mut buffer[..usize::from(self.sprites.counts[line])];
        if by_position {
            // Stable: equal positions keep their order.
            found.sort_by_key(|&index| self.oam[usize::from(index) * 4 + 1]);
        }
        found
    }

    /// Clocks by which the sprites of a line make drawing longer.
    pub fn sprite_delay(&mut self, line: u8) -> u64 {
        self.refresh_sprites();
        let scroll = self.scx & 7;
        if self.sprites.delays_scroll != scroll {
            self.sprites.delays_scroll = scroll;
            self.sprites.delays.fill(UNKNOWN);
        }
        let line_at = usize::from(line);
        if self.sprites.delays[line_at] == UNKNOWN {
            // At most 11 for each of the ten sprites.
            let delay: i32 = self.sprite_delays(line).map(|(_, delay)| delay).sum();
            self.sprites.delays[line_at] = delay as u8;
        }
        self.sprites.delays[line_at].into()
    }

    /// Left edge of each sprite of a line, and the clocks it holds up drawing.
    pub fn sprite_delays(&mut self, line: u8) -> impl Iterator<Item = (i32, i32)> {
        let mut buffer = [0; PER_LINE];
        let count = self.sprites_on(line, true, &mut buffer).len();
        let positions = buffer.map(|index| i32::from(self.sprite(index).x));
        let scroll = i32::from(self.scx & 7);
        let mut last_tile = -1;
        let on_screen = positions.into_iter().take(count).take_while(|&x| x < 168);
        on_screen.map(move |x| {
            // The first sprite over a background tile also waits for that tile.
            let (tile, inside) = ((x + scroll) / 8, (x + scroll) % 8);
            let wait = if tile == last_tile {
                0
            } else {
                5 - inside.min(5)
            };
            last_tile = tile;
            (x - 8, 6 + wait)
        })
    }
}
