//! A line of the sprites of a 2D unit.

use crate::memory::OAM;
use crate::screen::{Screen, View};
use crate::screen_backgrounds::spread;
use crate::video::WIDTH;

const THERE: u16 = 0x8000;
const COUNT: usize = 128;

/// Width and height by shape and size.
const SIZES: [[(u32, u32); 4]; 4] = [
    [(8, 8), (16, 16), (32, 32), (64, 64)],
    [(16, 8), (32, 8), (32, 16), (64, 32)],
    [(8, 16), (8, 32), (16, 32), (32, 64)],
    [(8, 8), (8, 8), (8, 8), (8, 8)],
];

/// Kinds of sprite.
const TRANSLUCENT: u32 = 1;
const WINDOW: u32 = 2;
const PICTURE: u32 = 3;

/// In [`Sprites::notes`], next to the priority in the lowest bits: a share of its own (from
/// bit 3 on, in 16ths) if it blends, or that it blends as the registers say.
pub const BLENDS: u8 = 4;
const SHARE: u32 = 3;

pub struct Sprites {
    /// As in the backgrounds.
    pub colors: [u16; WIDTH],
    pub notes: [u8; WIDTH],
    /// Pixels of sprites with mosaic, if there are any.
    mosaic: [bool; WIDTH],
    has_mosaic: bool,
    /// Pixels of the window that sprites make: all bits or none.
    pub window: [u32; WIDTH],
    /// Bits for the priorities that appear.
    pub priorities: u8,
    /// Whether any of them blends.
    pub blends: bool,
    is_clear: bool,
}

/// What all pixels of a sprite have in common.
struct Common {
    kind: u32,
    note: u8,
    has_mosaic: bool,
}

impl Sprites {
    pub fn new() -> Self {
        Self {
            colors: [0; WIDTH],
            notes: [0; WIDTH],
            mosaic: [false; WIDTH],
            has_mosaic: false,
            window: [0; WIDTH],
            priorities: 0,
            blends: false,
            is_clear: true,
        }
    }

    #[inline(always)]
    fn put(&mut self, x: i32, color: u16, common: &Common) {
        let Some(pixel) = self.colors.get_mut(x as usize) else {
            return;
        };
        let x = x as usize;
        if color & THERE == 0 {
            // Counts for the blocks of the mosaic, which also begin at invisible pixels.
            if *pixel == 0 && common.kind != WINDOW {
                self.mosaic[x] = common.has_mosaic;
                self.notes[x] = common.note;
            }
            return;
        }
        if common.kind == WINDOW {
            self.window[x] = u32::MAX;
        } else if *pixel == 0 || common.note & 3 < self.notes[x] & 3 {
            *pixel = color;
            self.notes[x] = common.note;
            self.mosaic[x] = common.has_mosaic;
        }
    }

    pub fn clear(&mut self) {
        if !self.is_clear {
            self.colors.fill(0);
            self.window.fill(0);
            self.mosaic.fill(false);
        }
        self.has_mosaic = false;
        (self.is_clear, self.blends, self.priorities) = (true, false, 0);
    }

    pub fn draw(&mut self, screen: &Screen, view: &View<'_>, line: usize) {
        self.clear();
        let entries = OAM + 0x400 * view.unit;
        for index in 0..COUNT {
            let [y, high, x, form] = view.memory.get::<4>(entries + 8 * index);
            // Switched off.
            if high & 3 == 2 {
                continue;
            }
            let form = u32::from(form);
            let (width, height) = SIZES[usize::from(high >> 6)][form as usize >> 6];
            let double = u32::from(high & 3 == 3);
            let row = (line as u32).wrapping_sub(y.into()) & 0xFF;
            if row >= height << double {
                continue;
            }
            let left = (form << 8 | u32::from(x)) & 0x1FF;
            let left = (left << 23) as i32 >> 23;
            if left + ((width << double) as i32) <= 0 {
                continue;
            }
            let sprite = Sprite {
                high: high.into(),
                form,
                last: view.memory.half(entries + 8 * index + 4).into(),
                left,
                size: [width, height],
            };
            self.is_clear = false;
            self.draw_one(screen, view, &sprite, line as u32, row);
        }
        let [across, _] = screen.mosaic(true);
        if self.has_mosaic && across > 1 {
            self.widen_blocks(across);
        }
    }

    fn draw_one(&mut self, screen: &Screen, view: &View<'_>, sprite: &Sprite, line: u32, row: u32) {
        let kind = sprite.high >> 2 & 3;
        let priority = (sprite.last >> 10 & 3) as u8;
        let share = sprite.last >> 12;
        let blends = match kind {
            TRANSLUCENT => BLENDS,
            PICTURE if share == 0 => return,
            PICTURE => BLENDS | ((share + 1) << SHARE) as u8,
            _ => 0,
        };
        let has_mosaic = sprite.high >> 4 & 1 != 0;
        self.has_mosaic |= has_mosaic;
        let common = Common {
            kind,
            note: priority | blends,
            has_mosaic,
        };
        if kind != WINDOW {
            self.priorities |= 1 << priority;
            self.blends |= blends != 0;
        }
        let down = if has_mosaic {
            screen.mosaic(true)[1]
        } else {
            1
        };
        // Blocks are counted from the screen's corner, but show nothing from outside the sprite.
        let row = row - (line % down as u32).min(row);
        let texels = Texels::new(screen, view, sprite, kind);
        if sprite.high & 1 != 0 {
            self.draw_turned(view, sprite, &common, &texels, row);
        } else {
            self.draw_straight(sprite, &common, &texels, row);
        }
    }

    /// Pixels of sprites with mosaic look like the first one of their block.
    fn widen_blocks(&mut self, across: usize) {
        for x in 1..WIDTH {
            let goes_on = self.mosaic[x] && self.mosaic[x - 1];
            if x % across != 0 && goes_on && self.notes[x] & 3 >= self.notes[x - 1] & 3 {
                self.colors[x] = self.colors[x - 1];
                self.notes[x] = self.notes[x - 1];
            }
        }
    }
    #[inline(always)]
    fn draw_straight(&mut self, sprite: &Sprite, common: &Common, texels: &Texels<'_>, row: u32) {
        let [width, height] = sprite.size;
        let row = if sprite.form >> 5 & 1 != 0 {
            height - 1 - row
        } else {
            row
        };
        let flips = sprite.form >> 4 & 1 != 0;
        for column in 0..width / 8 {
            let left = sprite.left + 8 * column as i32;
            if left <= -8 || left >= WIDTH as i32 {
                continue;
            }
            let source = if flips {
                width / 8 - 1 - column
            } else {
                column
            };
            let mut colors = texels.eight(source, row);
            if flips {
                colors.reverse();
            }
            for (x, color) in (left..).zip(colors) {
                self.put(x, color, common);
            }
        }
    }

    #[inline(always)]
    fn draw_turned(
        &mut self,
        view: &View<'_>,
        sprite: &Sprite,
        common: &Common,
        texels: &Texels<'_>,
        row: u32,
    ) {
        let [width, height] = sprite.size;
        let double = sprite.high >> 1 & 1;
        let group = OAM + 0x400 * view.unit + 0x20 * (sprite.form as usize >> 1 & 31);
        let [dx, down_x, dy, down_y] =
            [0, 1, 2, 3].map(|i| i32::from(view.memory.half(group + 6 + 8 * i) as i16));
        let across = (width << double) as i32;
        let from_middle = row as i32 - ((height << double) / 2) as i32;
        let mut x = down_x * from_middle - dx * (across / 2) + ((width as i32) << 7);
        let mut y = down_y * from_middle - dy * (across / 2) + ((height as i32) << 7);
        for left in sprite.left..sprite.left + across {
            let (at_x, at_y) = ((x >> 8) as u32, (y >> 8) as u32);
            if at_x < width && at_y < height {
                self.put(left, texels.one(at_x, at_y), common);
            }
            x += dx;
            y += dy;
        }
    }
}

struct Sprite {
    /// The upper halves of the first two attributes, and the third.
    high: u32,
    form: u32,
    last: u32,
    left: i32,
    size: [u32; 2],
}

/// Where a sprite's colours come from.
struct Texels<'a> {
    view: &'a View<'a>,
    first: u32,
    /// Bytes from one row of tiles, or of pixels in a picture, to the next.
    stride: u32,
    depth: Depth,
    palette: usize,
}

#[derive(Clone, Copy)]
enum Depth {
    Four,
    Eight,
    Direct,
}

impl<'a> Texels<'a> {
    fn new(screen: &Screen, view: &'a View<'a>, sprite: &Sprite, kind: u32) -> Self {
        let control = screen.control();
        let number = sprite.last & 0x3FF;
        let width = sprite.size[0];
        if kind == PICTURE {
            let (first, stride) = if control >> 6 & 1 != 0 {
                (number << (7 + (control >> 22 & 1)), 2 * width)
            } else {
                let mask = if control >> 5 & 1 != 0 { 31 } else { 15 };
                (
                    16 * (number & mask) + 128 * (number & !mask),
                    16 * (mask + 1),
                )
            };
            return Self {
                view,
                first,
                stride,
                depth: Depth::Direct,
                palette: 0,
            };
        }
        let has_256 = sprite.high >> 5 & 1 != 0;
        let in_rows = control >> 4 & 1 != 0;
        let (first, stride) = if in_rows {
            let stride = (4 * width) << u32::from(has_256);
            (number << (5 + (control >> 20 & 3)), stride)
        } else {
            let mask = if has_256 { !1 } else { !0 };
            (32 * (number & mask), 0x400)
        };
        let set = (sprite.last >> 12) as usize;
        let (depth, palette) = if !has_256 {
            (Depth::Four, view.palette(true) + 0x20 * set)
        } else if control >> 31 != 0 {
            (Depth::Eight, view.large_sprite_palettes() + 0x200 * set)
        } else {
            (Depth::Eight, view.palette(true))
        };
        Self {
            view,
            first,
            stride,
            depth,
            palette,
        }
    }

    /// The eight pixels of a tile in a row.
    #[inline(always)]
    fn eight(&self, column: u32, y: u32) -> [u16; 8] {
        let memory = self.view.memory;
        let row = self.first + (y >> 3) * self.stride;
        let indices = match self.depth {
            Depth::Four => {
                let place = self.view.sprite(row + 32 * column + 4 * (y & 7));
                spread(memory.word(place))
            }
            Depth::Eight => {
                let place = self.view.sprite(row + 64 * column + 8 * (y & 7));
                u64::from_le_bytes(memory.get(place))
            }
            Depth::Direct => {
                let place = self.view.sprite(self.first + y * self.stride + 16 * column);
                let colors: [u8; 16] = memory.get(place);
                return std::array::from_fn(|i| {
                    u16::from_le_bytes([colors[2 * i], colors[2 * i + 1]])
                });
            }
        };
        if indices == 0 {
            return [0; 8];
        }
        let colors: &[[u8; 2]; 256] = self.view.colors(self.palette);
        indices.to_le_bytes().map(|index| match index {
            0 => 0,
            index => u16::from_le_bytes(colors[usize::from(index)]) | THERE,
        })
    }

    #[inline(always)]
    fn one(&self, x: u32, y: u32) -> u16 {
        let memory = self.view.memory;
        let row = self.first + (y >> 3) * self.stride;
        let index = match self.depth {
            Depth::Four => {
                let place = self
                    .view
                    .sprite(row + 32 * (x >> 3) + 4 * (y & 7) + (x & 7) / 2);
                memory.get::<1>(place)[0] >> (4 * (x & 1)) & 15
            }
            Depth::Eight => {
                let place = self
                    .view
                    .sprite(row + 64 * (x >> 3) + 8 * (y & 7) + (x & 7));
                memory.get::<1>(place)[0]
            }
            Depth::Direct => {
                return memory.half(self.view.sprite(self.first + y * self.stride + 2 * x));
            }
        };
        if index == 0 {
            0
        } else {
            memory.half(self.palette + 2 * usize::from(index)) | THERE
        }
    }
}
