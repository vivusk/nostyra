//! Sprites.

use crate::console::{HEIGHT, WIDTH};
use crate::ppu::{Registers, HBLANK_FREE, SPRITES_IN_A_ROW};
use crate::ppu_backgrounds::{mirror, widen};
use crate::ppu_line::{sprite_attributes, Row, Uses, BANKS, BLOCK_BITS, RANK};

/// Clocks the chip has per line to draw sprites, and fewer if HBlank is kept free.
const TIME: i32 = 1210;
const SHORT_TIME: i32 = 954;

/// A pixel that a rotated sprite leaves alone. No other has a rank of zero.
const OUTSIDE: u16 = 1;

const HALF_TRANSPARENT: u16 = 1;
const WINDOW: u16 = 2;
const FORBIDDEN: u16 = 3;

/// Their tiles begin here in video memory.
const TILES: usize = 0x1_0000;
const TILES_SIZE: usize = 0x8000;

/// Width and height by shape and size.
const SIZES: [[(u8, u8); 4]; 4] = [
    [(8, 8), (16, 16), (32, 32), (64, 64)],
    [(16, 8), (32, 8), (32, 16), (64, 32)],
    [(8, 16), (8, 32), (16, 32), (32, 64)],
    [(8, 8), (8, 8), (8, 8), (8, 8)],
];

pub struct Sprites {
    /// Sprite memory changed since the lists were made.
    pub stale: bool,
    /// Which sprites touch each line, one bit per sprite.
    on_line: Box<[u128; HEIGHT]>,
    /// A number for all that sprite memory says about these.
    fingerprints: Box<[u64; HEIGHT]>,
}

/// One entry of sprite memory.
struct Sprite {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    /// The size on the screen, twice as large if the sprite asks for it.
    shown_width: i32,
    shown_height: i32,
    is_affine: bool,
    mode: u16,
    has_mosaic: bool,
    many_colors: bool,
    attributes: [u16; 3],
}

impl Sprite {
    fn read(oam: &[u8], index: usize) -> Option<Self> {
        let entry = oam.get(8 * index..8 * index + 6)?;
        let a = [0, 2, 4].map(|at| u16::from_le_bytes([entry[at], entry[at + 1]]));
        let is_affine = a[0] >> 8 & 1 != 0;
        let double = a[0] >> 9 & 1 != 0;
        let mode = a[0] >> 10 & 3;
        if !is_affine && double || mode == FORBIDDEN {
            return None;
        }
        let (width, height) = SIZES[usize::from(a[0] >> 14)][usize::from(a[1] >> 14)];
        let (width, height) = (i32::from(width), i32::from(height));
        let grow = i32::from(is_affine && double);
        let y = i32::from(a[0] & 0xFF);
        Some(Self {
            x: i32::from((a[1] << 7) as i16 >> 7),
            // Below the picture means above it.
            y: if y >= HEIGHT as i32 { y - 256 } else { y },
            width,
            height,
            shown_width: width << grow,
            shown_height: height << grow,
            is_affine,
            mode,
            has_mosaic: a[0] >> 12 & 1 != 0,
            many_colors: a[0] >> 13 & 1 != 0,
            attributes: a,
        })
    }

    fn is_visible(&self) -> bool {
        self.x < WIDTH as i32 && self.x + self.shown_width > 0
    }

    /// Its matrix: PA to PD.
    fn matrix(&self, oam: &[u8]) -> [i16; 4] {
        let group = usize::from(self.attributes[1] >> 9 & 31) * 32;
        [6, 14, 22, 30].map(|at| i16::from_le_bytes([oam[group + at], oam[group + at + 1]]))
    }
}

/// Where a sprite's pixels are.
struct Tiles<'a> {
    memory: &'a [u8; TILES_SIZE],
    first: usize,
    /// Tiles (of 32 bytes) from one row of tiles to the next.
    row: usize,
    many_colors: bool,
    /// The lowest tile that may be shown: in bitmap modes the others are part of the bitmap.
    lowest: usize,
}

impl Tiles<'_> {
    /// Where the row of a tile begins, if it may be shown.
    #[inline(always)]
    fn row_of_tile(&self, column: usize, y: usize) -> Option<usize> {
        let across = column << u32::from(self.many_colors);
        let tile = (self.first + y / 8 * self.row + across) & 0x3FF;
        let bytes = if self.many_colors { 8 } else { 4 };
        (tile >= self.lowest).then_some((tile * 32 + y % 8 * bytes) & (TILES_SIZE - 1))
    }

    #[inline(always)]
    fn pixel(&self, x: usize, y: usize) -> u16 {
        let Some(row) = self.row_of_tile(x / 8, y) else {
            return 0;
        };
        if self.many_colors {
            u16::from(self.memory[(row + x % 8) & (TILES_SIZE - 1)])
        } else {
            let both = self.memory[(row + x % 8 / 2) & (TILES_SIZE - 1)];
            u16::from(both >> (4 * (x & 1)) & 15)
        }
    }

    /// Eight pixels at once, with attributes on those that are not transparent.
    #[inline(always)]
    fn eight(&self, row: usize, mirrored: bool, attributes: u16) -> [u16; 8] {
        let mut result = [0; 8];
        if self.many_colors {
            for (x, target) in result.iter_mut().enumerate() {
                let x = if mirrored { 7 - x } else { x };
                let pixel = u16::from(self.memory[(row + x) & (TILES_SIZE - 1)]);
                *target = if pixel != 0 { pixel | attributes } else { 0 };
            }
        } else {
            let bytes = [0, 1, 2, 3].map(|i| self.memory[(row + i) & (TILES_SIZE - 1)]);
            let mut pixels = u32::from_le_bytes(bytes);
            if mirrored {
                pixels = mirror(pixels);
            }
            result[..4].copy_from_slice(&widen(pixels, attributes));
            result[4..].copy_from_slice(&widen(pixels >> 16, attributes));
        }
        result
    }
}

/// What a line of sprites is drawn into.
pub struct Target<'a> {
    pub row: &'a mut Row,
    pub window: &'a mut [bool; WIDTH],
    pub uses: &'a mut Uses,
}

impl Sprites {
    pub fn new() -> Self {
        Self {
            stale: true,
            on_line: Box::new([0; HEIGHT]),
            fingerprints: Box::new([0; HEIGHT]),
        }
    }

    #[inline(never)]
    fn sort(&mut self, oam: &[u8]) {
        self.on_line.fill(0);
        self.fingerprints.fill(0);
        for index in 0..128 {
            let Some(sprite) = Sprite::read(oam, index) else {
                continue;
            };
            let word = |parts: [u16; 4]| parts.iter().fold(0, |all, &p| all << 16 | u64::from(p));
            let [a, b, c] = sprite.attributes;
            let mut print = word([index as u16, a, b, c]);
            if sprite.is_affine {
                let matrix = sprite.matrix(oam).map(|part| part as u16);
                print = mix(print, word(matrix));
            }
            let mut mark = |from: i32, to: i32| {
                let [from, to] = [from, to].map(|y| y.clamp(0, HEIGHT as i32) as usize);
                if from >= to {
                    return;
                }
                let lines = self.on_line[from..to].iter_mut();
                for (line, all) in lines.zip(&mut self.fingerprints[from..to]) {
                    *line |= 1 << index;
                    *all = mix(*all, print);
                }
            };
            mark(sprite.y, sprite.y + sprite.shown_height);
            // Very tall ones reach over the lower edge and come in at the top.
            mark(0, sprite.y + sprite.shown_height - 256);
        }
        self.stale = false;
    }

    /// Two lines with the same number have the same sprites at the same places.
    #[inline]
    pub fn fingerprint(&mut self, oam: &[u8], line: usize) -> u64 {
        if self.stale {
            self.sort(oam);
        }
        self.fingerprints[line]
    }

    /// Draws all sprites of a line. True if there is a half transparent one.
    pub fn draw(
        &self,
        r: &Registers,
        vram: &[u8],
        oam: &[u8],
        line: usize,
        mut target: Target<'_>,
    ) -> bool {
        let Some(tiles) = vram[TILES..].first_chunk() else {
            return false;
        };
        let mut time = if r.control & HBLANK_FREE != 0 {
            SHORT_TIME
        } else {
            TIME
        };
        let mut half_transparent = false;
        let mut left = self.on_line[line];
        while left != 0 && time > 0 {
            let index = left.trailing_zeros() as usize;
            left &= left - 1;
            let Some(sprite) = Sprite::read(oam, index) else {
                continue;
            };
            time -= if sprite.is_affine {
                10 + 2 * sprite.shown_width
            } else {
                sprite.shown_width
            };
            if sprite.is_visible() {
                half_transparent |= sprite.mode == HALF_TRANSPARENT;
                draw_sprite(&sprite, r, tiles, oam, line as i32, &mut target);
            }
        }
        half_transparent
    }
}

/// Mixes a number into a fingerprint.
fn mix(all: u64, new: u64) -> u64 {
    let mixed = (all ^ new).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed ^ mixed >> 32).rotate_left(17).wrapping_add(1)
}

#[inline(never)]
fn draw_sprite(
    sprite: &Sprite,
    r: &Registers,
    memory: &[u8; TILES_SIZE],
    oam: &[u8],
    line: i32,
    target: &mut Target<'_>,
) {
    let a = &sprite.attributes;
    let in_a_row = r.control & SPRITES_IN_A_ROW != 0;
    let mut attributes = sprite_attributes(r, a[2] >> 10 & 3, sprite.mode == HALF_TRANSPARENT);
    if sprite.many_colors {
        *target.uses |= 0xFFFF << (BANKS + 16);
    } else {
        attributes |= a[2] >> 12 << 4;
        *target.uses |= 1 << (BANKS + 16 + u32::from(a[2] >> 12));
    }
    let tiles = Tiles {
        memory,
        first: usize::from(a[2] & 0x3FF)
            & if sprite.many_colors && !in_a_row {
                !1
            } else {
                !0
            },
        row: if in_a_row {
            sprite.width as usize / 8 * if sprite.many_colors { 2 } else { 1 }
        } else {
            32
        },
        many_colors: sprite.many_colors,
        lowest: if r.control & 7 >= 3 { 512 } else { 0 },
    };
    let [across, down] = if sprite.has_mosaic {
        [r.mosaic >> 8 & 15, r.mosaic >> 12].map(|size| i32::from(size) + 1)
    } else {
        [1, 1]
    };
    let top = if line < sprite.y {
        sprite.y - 256
    } else {
        sprite.y
    };
    let row = (line - line % down).max(top) - top;
    // The part of it that is on the screen.
    let start = sprite.x.max(0);
    let end = (sprite.x + sprite.shown_width).min(WIDTH as i32);
    let mut pixels = [if sprite.is_affine { OUTSIDE } else { 0 }; 128];
    if sprite.is_affine {
        let [a, b, c, d] = sprite.matrix(oam).map(i32::from);
        // Any of its tiles, which may lie all over the map of 32 by 32.
        let rows = sprite.height as usize / 8;
        let size = ((rows - 1) * tiles.row + sprite.width as usize / 8 * 2) * 32;
        for offset in (0..size).step_by(0x400).chain([size - 1]) {
            let at = (tiles.first * 32 + offset) & (TILES_SIZE - 1);
            *target.uses |= 1 << ((TILES + at) >> BLOCK_BITS);
        }
        let dy = row - sprite.shown_height / 2;
        for x in start..end {
            let column = (x - x % across).max(sprite.x) - sprite.x;
            let dx = column - sprite.shown_width / 2;
            let u = ((a * dx + b * dy) >> 8) + sprite.width / 2;
            let v = ((c * dx + d * dy) >> 8) + sprite.height / 2;
            if (0..sprite.width).contains(&u) && (0..sprite.height).contains(&v) {
                let pixel = tiles.pixel(u as usize, v as usize);
                let place = &mut pixels[(x - sprite.x) as usize & 127];
                *place = if pixel != 0 { pixel | attributes } else { 0 };
            }
        }
    } else {
        let mirrored = a[1] >> 12 & 1 != 0;
        let row = if a[1] >> 13 & 1 != 0 {
            sprite.height - 1 - row
        } else {
            row
        };
        let columns = sprite.width as usize / 8;
        for (column, eight) in pixels.as_chunks_mut().0[..columns].iter_mut().enumerate() {
            let column = if mirrored {
                columns - 1 - column
            } else {
                column
            };
            if let Some(at) = tiles.row_of_tile(column, row as usize) {
                *target.uses |= 1 << ((TILES + at) >> BLOCK_BITS);
                *eight = tiles.eight(at, mirrored, attributes);
            }
        }
        if across > 1 {
            for x in start..end {
                let column = (x - x % across).max(sprite.x) - sprite.x;
                pixels[(x - sprite.x) as usize & 127] = pixels[column as usize & 127];
            }
        }
    }
    let visible = &pixels[(start - sprite.x) as usize..(end - sprite.x) as usize];
    let place = start as usize..end as usize;
    if sprite.mode == WINDOW {
        for (inside, &pixel) in target.window[place].iter_mut().zip(visible) {
            *inside |= pixel & RANK != 0;
        }
        return;
    }
    let rank = attributes & RANK;
    for (old, &new) in target.row[place].iter_mut().zip(visible) {
        // Even a transparent pixel hands its priority on to what is there.
        let moved = if *old != 0 { *old & !RANK | rank } else { 0 };
        let result = if new != 0 { new } else { moved };
        let covers = (rank > *old & RANK) & (new != OUTSIDE);
        *old = if covers { result } else { *old };
    }
}
