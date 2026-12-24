//! Sprites: which ones are on a line, fetching them, and when sprite 0 hits.

use crate::ppu::*;
use crate::ppu_line_cache::tile_pixels;

const PER_LINE: usize = 8;
/// The PPU also looks for the sprites of the line after the picture.
const LINES: usize = HEIGHT + 1;

/// A sprite fetched for the next line.
#[derive(Clone, Copy, Default)]
pub struct Fetched {
    pub x: u8,
    pub attributes: u8,
    pub low: u8,
    pub high: u8,
}

/// The sprites of the current line, or of the next one while they are fetched.
pub struct Sprites {
    pub slots: [Fetched; PER_LINE],
    pub count: usize,
    /// How many are fetched already.
    pub fetched: usize,
    /// The first one is sprite 0.
    pub zero: bool,
    /// The line as sprite pixels, see [`Ppu::merge_sprites`], if `merged`. Only made for
    /// lines drawn dot by dot.
    pub row: SpriteRow,
    pub merged: bool,
}

/// Room for sprites that stick out on the right.
pub type SpriteRow = [u8; WIDTH + 8];

impl Default for Sprites {
    fn default() -> Self {
        Self {
            slots: Default::default(),
            count: 0,
            fetched: 0,
            zero: false,
            row: [0; WIDTH + 8],
            merged: false,
        }
    }
}

impl Sprites {
    #[inline(always)]
    pub fn clear(&mut self) {
        self.count = 0;
        self.fetched = 0;
        self.zero = false;
        self.merged = false;
    }
}

/// Which sprites each line of the picture shows, worked out for a whole frame at a time.
pub struct SpriteRows {
    stale: bool,
    tall: bool,
    numbers: [[u8; PER_LINE]; LINES],
    counts: [u8; LINES],
    /// A bit for each of the eight places of a line: tall sprites are fetched from the right
    /// half of the pattern memory. So is tile 0xFF for empty places.
    right: [u8; LINES],
    /// Whether any line has eight or more, and the dot of the line before at which the PPU
    /// notices that there are too many, or 0.
    crowded: bool,
    overflows: [i16; LINES],
}

impl Default for SpriteRows {
    fn default() -> Self {
        Self {
            stale: true,
            tall: false,
            numbers: [[0; PER_LINE]; LINES],
            counts: [0; LINES],
            right: [0xFF; LINES],
            crowded: false,
            overflows: [0; LINES],
        }
    }
}

impl SpriteRows {
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    #[inline(always)]
    fn update(&mut self, oam: &[u8; 256], tall: bool) {
        if self.stale || self.tall != tall {
            self.sort(oam, tall);
        }
    }

    fn sort(&mut self, oam: &[u8; 256], tall: bool) {
        (self.stale, self.tall) = (false, tall);
        self.counts = [0; LINES];
        self.right = [0xFF; LINES];
        self.crowded = false;
        let height = if tall { 16 } else { 8 };
        for (number, sprite) in oam.as_chunks::<4>().0.iter().enumerate() {
            // The PPU looks for the sprites of a line during the line before it.
            let first = usize::from(sprite[0]) + 1;
            let lines = first.min(LINES)..(first + height).min(LINES);
            let left = !sprite[1] & 1;
            let counts = self.counts[lines.clone()].iter_mut();
            let rows = self.numbers[lines.clone()].iter_mut();
            for ((count, numbers), right) in counts.zip(rows).zip(&mut self.right[lines]) {
                if let Some(slot) = numbers.get_mut(usize::from(*count)) {
                    *slot = number as u8;
                    *right &= !(left << *count);
                    *count += 1;
                    self.crowded |= usize::from(*count) == PER_LINE;
                }
            }
        }
        if self.crowded {
            self.overflows = std::array::from_fn(|line| self.overflow_dot(oam, line));
        }
    }

    /// After eight sprites the PPU goes on looking, but steps through the bytes of the
    /// sprites diagonally and so takes other bytes for vertical positions.
    fn overflow_dot(&self, oam: &[u8; 256], line: usize) -> i16 {
        if usize::from(self.counts[line]) < PER_LINE {
            return 0;
        }
        let height = if self.tall { 16 } else { 8 };
        let on_line = |y: u8| (usize::from(y) + 1..usize::from(y) + 1 + height).contains(&line);
        let last = usize::from(self.numbers[line][PER_LINE - 1]);
        // Two dots for each sprite, twelve more for copying one that is on the line.
        let mut dot = 65 + 2 * (last + 1) + 6 * PER_LINE;
        let mut byte = 0;
        for number in last + 1..64 {
            if on_line(oam[number * 4 + byte]) {
                return dot as i16 + 1;
            }
            byte = (byte + 1) % 4;
            dot += 2;
        }
        0
    }

    #[inline(always)]
    fn numbers_on(&self, line: usize) -> &[u8] {
        match (self.numbers.get(line), self.counts.get(line)) {
            (Some(numbers), Some(&count)) => &numbers[..usize::from(count).min(PER_LINE)],
            _ => &[],
        }
    }
}

impl Ppu {
    /// The sprites that `line` shows, by number.
    #[inline(always)]
    pub(crate) fn sprites_on(&mut self, line: usize) -> &[u8] {
        self.sprite_rows
            .update(&self.oam, self.control & TALL_SPRITES != 0);
        self.sprite_rows.numbers_on(line)
    }

    /// Which of the eight places of `line` fetch from the right half, if sprites are tall.
    #[inline(always)]
    pub(crate) fn right_sprites(&mut self, line: usize) -> u8 {
        self.sprite_rows.update(&self.oam, true);
        self.sprite_rows.right.get(line).copied().unwrap_or(0xFF)
    }

    /// The dot of this frame at which the PPU, looking for the sprites of `line`, notices
    /// that there are too many.
    pub(crate) fn overflow_on(&mut self, line: usize) -> Option<i32> {
        self.sprite_rows
            .update(&self.oam, self.control & TALL_SPRITES != 0);
        if !self.sprite_rows.crowded {
            return None;
        }
        match self.sprite_rows.overflows.get(line) {
            Some(0) | None => None,
            Some(&dot) => Some(self.pre_render + line as i32 * LINE + i32::from(dot)),
        }
    }

    /// The next time that happens if nothing changes.
    pub(crate) fn next_overflow(&mut self) -> Option<i32> {
        let line = ((self.line_start - self.pre_render) / LINE).max(1) as usize;
        (line..LINES).find_map(|line| self.overflow_on(line).filter(|&dot| dot >= self.pos))
    }

    /// The end of a line's picture: finds the sprites of the next one.
    #[inline(always)]
    pub(crate) fn find_sprites(&mut self, line: usize) {
        self.sprites.clear();
        let numbers = self.sprites_on(line);
        let (count, zero) = (numbers.len(), numbers.first() == Some(&0));
        (self.sprites.count, self.sprites.zero) = (count, zero);
    }

    /// The pattern address of a sprite for a line of the picture.
    #[inline(always)]
    fn sprite_pattern(&self, sprite: [u8; 4], line: usize) -> u16 {
        let [y, tile, attributes, _] = sprite;
        let tall = self.control & TALL_SPRITES != 0;
        let last_row = if tall { 15 } else { 7 };
        let mut row = (line as u16).wrapping_sub(u16::from(y) + 1) & last_row;
        if attributes & 0x80 != 0 {
            row ^= last_row;
        }
        let tile = u16::from(tile);
        if tall {
            (tile & 1) << 12 | (tile & 0xFE) << 4 | (row & 8) << 1 | row & 7
        } else {
            u16::from(self.control & SPRITE_TABLE) << 9 | tile << 4 | row
        }
    }

    #[inline(always)]
    fn sprite(&self, number: u8) -> [u8; 4] {
        let at = usize::from(number & 63) * 4;
        std::array::from_fn(|i| self.oam[(at + i) & 0xFF])
    }

    #[inline(always)]
    fn sprite_planes(&self, pattern: u16, attributes: u8) -> (u8, u8) {
        let at =
            self.sprite_chr[usize::from(pattern >> 10 & 7)] as usize + usize::from(pattern & 0x3FF);
        let (low, high) = match self.memory.get(at..at + 9) {
            Some(planes) => (planes[0], planes[8]),
            None => (0, 0),
        };
        if attributes & 0x40 != 0 {
            (low.reverse_bits(), high.reverse_bits())
        } else {
            (low, high)
        }
    }

    #[inline(always)]
    fn fetched(&self, sprite: [u8; 4], pattern: u16) -> Fetched {
        let (low, high) = self.sprite_planes(pattern, sprite[2]);
        Fetched {
            x: sprite[3],
            attributes: sprite[2],
            low,
            high,
        }
    }

    /// Sprite 0 as it would be fetched now for `line`, which is one of its lines.
    pub(crate) fn sprite_zero(&self, line: usize) -> Fetched {
        let sprite = self.sprite(0);
        self.fetched(sprite, self.sprite_pattern(sprite, line))
    }

    /// Fetches sprites for `line` up to slot `until`.
    #[inline(always)]
    pub(crate) fn fetch_sprites(&mut self, line: usize, until: usize) {
        while self.sprites.fetched < until.min(self.sprites.count) {
            let slot = self.sprites.fetched;
            let number = self.sprite_rows.numbers_on(line).get(slot).copied();
            // Sprites that moved since they were found.
            let sprite = self.sprite(number.unwrap_or(63));
            let pattern = self.sprite_pattern(sprite, line);
            self.sprites.slots[slot] = self.fetched(sprite, pattern);
            self.sprites.fetched += 1;
            self.watch_fetch(pattern);
        }
        if self.source.latched() && until == PER_LINE {
            // Empty slots fetch tile 0xFF, which switches nothing.
            self.sprites.fetched = self.sprites.count;
        }
    }

    /// Puts the sprites of the current line into an empty row: colour number 16 to 31, plus
    /// 0x20 = behind the background, 0x40 = sprite 0. 0 where there is none.
    #[inline(always)]
    pub(crate) fn merge_sprites(&self, row: &mut SpriteRow) {
        for (slot, sprite) in self.sprites.slots[..self.sprites.count]
            .iter()
            .enumerate()
            .rev()
        {
            let palette = 4 | sprite.attributes & 3;
            let pixels = tile_pixels(sprite.low, sprite.high, palette);
            let mut flags = u64::from(sprite.attributes & 0x20);
            if slot == 0 && self.sprites.zero {
                flags |= 0x40;
            }
            // Bit 4 is set in every pixel that shows.
            let shows = pixels >> 4 & 0x0101_0101_0101_0101;
            let place = &mut row[usize::from(sprite.x)..][..8];
            let mut below = [0; 8];
            below.copy_from_slice(place);
            let merged = u64::from_le_bytes(below) & !(shows * 0xFF) | pixels | (shows * flags);
            place.copy_from_slice(&merged.to_le_bytes());
        }
    }

    /// Opaque background pixels from column `x` on, the first in the highest bit, on the
    /// line that starts at `v`.
    pub(crate) fn background_shape(&self, v: u16, x: u8) -> u8 {
        let x = u16::from(x) + u16::from(self.fine_x);
        let table = u16::from(self.control & BACKGROUND_TABLE) << 8;
        let shape = |v: u16| {
            let nametable = self.nametables[usize::from(v >> 10 & 3)] as usize;
            let tile = self.byte(nametable + usize::from(v & 0x3FF));
            let at = self.offset(table | u16::from(tile) << 4 | v >> 12);
            u16::from(self.byte(at) | self.byte(at + 8))
        };
        let first = step_x(v, x / 8);
        let both = shape(first) << 8 | shape(step_x(first, 1));
        (both << (x % 8) >> 8) as u8
    }

    /// The column where sprite 0 meets the background, whose opaque pixels from a column on
    /// `background` tells.
    #[inline(always)]
    pub(crate) fn hit_column(&self, sprite: Fetched, background: impl Fn(u8) -> u8) -> Option<u8> {
        if self.mask & RENDERING != RENDERING {
            return None;
        }
        let mut shape = sprite.low | sprite.high;
        let x = sprite.x;
        if self.mask & (BACKGROUND_LEFT | SPRITES_LEFT) != BACKGROUND_LEFT | SPRITES_LEFT {
            // Nothing hits in the first eight columns.
            shape &= 0xFFu8
                .checked_shr(8u32.saturating_sub(x.into()))
                .unwrap_or(0);
        }
        // Nor in the last one.
        if x > 247 {
            shape &= !(0xFF_u8.checked_shr(u32::from(255 - x)).unwrap_or(0));
        }
        if shape == 0 {
            return None;
        }
        shape &= background(x);
        (shape != 0).then(|| x + shape.leading_zeros() as u8)
    }
}
