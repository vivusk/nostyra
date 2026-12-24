//! Sprites.

use crate::console::{HEIGHT, WIDTH};
use crate::ppu::{Registers, HBLANK_FREE, SPRITES_IN_A_ROW};
use crate::ppu_line::{sprite_rank, Row, HALF_TRANSPARENT, RANK};

/// Clocks the chip has per line to draw sprites, and fewer if HBlank is kept free.
const TIME: i32 = 1210;
const SHORT_TIME: i32 = 954;

const WINDOW: u16 = 2;
const FORBIDDEN: u16 = 3;

/// Width and height by shape and size.
const SIZES: [[(u8, u8); 4]; 4] = [
    [(8, 8), (16, 16), (32, 32), (64, 64)],
    [(16, 8), (32, 8), (32, 16), (64, 32)],
    [(8, 16), (8, 32), (16, 32), (32, 64)],
    [(8, 8), (8, 8), (8, 8), (8, 8)],
];

pub struct Sprites {
    /// Sprite memory changed since `on_line` was made.
    pub stale: bool,
    /// Which sprites touch each line, one bit per sprite.
    on_line: Box<[u128; HEIGHT]>,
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
}

/// Where a sprite's pixels are.
struct Tiles<'a> {
    vram: &'a [u8],
    first: usize,
    /// Tiles (of 32 bytes) from one row of tiles to the next.
    row: usize,
    many_colors: bool,
    /// The lowest tile that may be shown: in bitmap modes the others are part of the bitmap.
    lowest: usize,
}

impl Tiles<'_> {
    #[inline(always)]
    fn pixel(&self, x: usize, y: usize) -> u16 {
        let across = if self.many_colors { x / 8 * 2 } else { x / 8 };
        let tile = (self.first + y / 8 * self.row + across) & 0x3FF;
        if tile < self.lowest {
            return 0;
        }
        let start = 0x1_0000 + tile * 32;
        if self.many_colors {
            // The last tile's second half would lie behind the end.
            let at = start + y % 8 * 8 + x % 8;
            u16::from(self.vram[0x1_0000 | at & 0x7FFF])
        } else {
            let both = self.vram[start + y % 8 * 4 + x % 8 / 2];
            u16::from(both >> (4 * (x & 1)) & 15)
        }
    }
}

impl Sprites {
    pub fn new() -> Self {
        Self {
            stale: true,
            on_line: Box::new([0; HEIGHT]),
        }
    }

    fn sort(&mut self, oam: &[u8]) {
        self.on_line.fill(0);
        for index in 0..128 {
            let Some(sprite) = Sprite::read(oam, index) else {
                continue;
            };
            let mut mark = |from: i32, to: i32| {
                let [from, to] = [from, to].map(|y| y.clamp(0, HEIGHT as i32) as usize);
                for line in &mut self.on_line[from..to] {
                    *line |= 1 << index;
                }
            };
            mark(sprite.y, sprite.y + sprite.shown_height);
            // Very tall ones reach over the lower edge and come in at the top.
            mark(0, sprite.y + sprite.shown_height - 256);
        }
        self.stale = false;
    }

    /// Draws all sprites of a line. True if there is a half transparent one.
    pub fn draw(
        &mut self,
        r: &Registers,
        vram: &[u8],
        oam: &[u8],
        line: usize,
        out: &mut Row,
        window: &mut [bool; WIDTH],
    ) -> bool {
        if self.stale {
            self.sort(oam);
        }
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
            if sprite.x >= WIDTH as i32 || sprite.x + sprite.shown_width <= 0 {
                continue;
            }
            half_transparent |= sprite.mode == 1;
            draw_sprite(&sprite, r, vram, oam, line as i32, out, window);
        }
        half_transparent
    }
}

fn draw_sprite(
    sprite: &Sprite,
    r: &Registers,
    vram: &[u8],
    oam: &[u8],
    line: i32,
    out: &mut Row,
    window: &mut [bool; WIDTH],
) {
    let a = &sprite.attributes;
    let rank = sprite_rank(a[2] >> 10 & 3);
    let mut attributes = rank | 0x100;
    if sprite.mode == 1 {
        attributes |= HALF_TRANSPARENT;
    }
    if !sprite.many_colors {
        attributes |= a[2] >> 12 << 4;
    }
    let in_a_row = r.control & SPRITES_IN_A_ROW != 0;
    let tiles = Tiles {
        vram,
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
    let mut put = |x: i32, pixel: u16| {
        let x = x as usize;
        if sprite.mode == WINDOW {
            window[x] |= pixel != 0;
            return;
        }
        let old = out[x];
        if rank > old & RANK {
            if pixel != 0 {
                out[x] = attributes | pixel;
            } else if old != 0 {
                // Even a transparent pixel hands its priority on to what is there.
                out[x] = old & !RANK | rank;
            }
        }
    };
    let start = sprite.x.max(0);
    let end = (sprite.x + sprite.shown_width).min(WIDTH as i32);
    let matrix = if sprite.is_affine {
        let group = usize::from(a[1] >> 9 & 31) * 32;
        [6, 14, 22, 30]
            .map(|at| i32::from(i16::from_le_bytes([oam[group + at], oam[group + at + 1]])))
    } else {
        [0x100, 0, 0, 0x100]
    };
    for x in start..end {
        let column = (x - x % across).max(sprite.x) - sprite.x;
        let (u, v) = if sprite.is_affine {
            let [dx, dy] = [
                column - sprite.shown_width / 2,
                row - sprite.shown_height / 2,
            ];
            let u = ((matrix[0] * dx + matrix[1] * dy) >> 8) + sprite.width / 2;
            let v = ((matrix[2] * dx + matrix[3] * dy) >> 8) + sprite.height / 2;
            if !(0..sprite.width).contains(&u) || !(0..sprite.height).contains(&v) {
                continue;
            }
            (u, v)
        } else {
            let mirrored = |at: i32, size: i32, flag: u16| {
                if a[1] >> flag & 1 != 0 {
                    size - 1 - at
                } else {
                    at
                }
            };
            (
                mirrored(column, sprite.width, 12),
                mirrored(row, sprite.height, 13),
            )
        };
        put(x, tiles.pixel(u as usize, v as usize));
    }
}
