//! From colours and texture coordinates to pixels in video memory.

pub const WIDTH: usize = 1024;
pub const HEIGHT: usize = 512;
pub const PIXELS: usize = WIDTH * HEIGHT;

pub type Vram = [u16; PIXELS];

/// Marks a pixel that masked drawing must not touch, or a half-transparent texel.
pub const MASK: u16 = 0x8000;

/// Fraction bits of [`Values`].
pub const FRACTION: u32 = 12;

/// Where the shape gets its pixels from: how [`Paint::texture`] is stored.
pub mod texture {
    pub const NONE: u8 = 0;
    pub const FOUR_BITS: u8 = 1;
    pub const EIGHT_BITS: u8 = 2;
    pub const DIRECT: u8 = 3;
}

/// What the colour of a shape does.
pub mod shade {
    /// The same for all pixels; textures stay as they are.
    pub const FLAT: u8 = 0;
    /// The same for all pixels, multiplied with the texture.
    pub const TINT: u8 = 1;
    /// Changes from pixel to pixel; multiplied with a texture, if there is one.
    pub const SMOOTH: u8 = 2;
}

/// What changes from pixel to pixel, with [`FRACTION`] bits.
#[derive(Clone, Copy, Default)]
pub struct Values {
    /// Red, green, blue.
    pub color: [i32; 3],
    /// Texture coordinates.
    pub place: [i32; 2],
}

impl Values {
    pub fn map(mut self, other: Self, change: impl Fn(i32, i32) -> i32) -> Self {
        for (a, b) in self.color.iter_mut().zip(other.color) {
            *a = change(*a, b);
        }
        for (a, b) in self.place.iter_mut().zip(other.place) {
            *a = change(*a, b);
        }
        self
    }

    /// `count` steps on.
    pub fn after(self, step: Self, count: i32) -> Self {
        self.map(step, |a, b| a.wrapping_add(b.wrapping_mul(count)))
    }
}

/// How a shape is painted.
#[derive(Clone, Copy)]
pub struct Paint {
    pub texture: u8,
    pub shade: u8,
    /// Half transparent, and in which of the four ways.
    pub blends: bool,
    pub blend_mode: u8,
    pub dithers: bool,
    /// The colour of all pixels without a texture and with flat shade.
    pub flat: u16,
    /// Goes into each pixel.
    pub set_mask: u16,
    /// Leave marked pixels alone.
    pub checks_mask: bool,
    /// Upper left corner of the texture page.
    pub page: [u32; 2],
    /// The texture window: bits of the coordinates to keep, and bits to add.
    pub window_keep: [u32; 2],
    pub window_add: [u32; 2],
}

/// A row of pixels: draws `length` pixels from an index on.
pub type Row = fn(&mut Vram, &[u16; 256], &Paint, [i32; 2], i32, Values, Values);

/// Colours with 8 bits, or up to twice as bright from a texture, to 5 bits; with one row for
/// each place in the dither pattern, and one without dithering.
static LEVELS: [[u8; 512]; 17] = levels();

const fn levels() -> [[u8; 512]; 17] {
    const OFFSETS: [i32; 17] = [
        -4, 0, -3, 1, 2, -2, 3, -1, -3, 1, -4, 0, 3, -1, 2, -2, /* none */ 0,
    ];
    let mut table = [[0; 512]; 17];
    let mut row = 0;
    while row < 17 {
        let mut value = 0;
        while value < 512 {
            let level = value as i32 + OFFSETS[row];
            table[row][value] = if level < 0 {
                0
            } else if level > 255 {
                31
            } else {
                (level >> 3) as u8
            };
            value += 1;
        }
        row += 1;
    }
    table
}

pub fn pack(color: [u32; 3]) -> u16 {
    (color[0] >> 3 | color[1] >> 3 << 5 | color[2] >> 3 << 10) as u16
}

/// Spreads the channels so that each has room for a carry above.
fn spread(color: u32) -> u32 {
    color & 0x7C1F | (color & 0x3E0) << 16
}

/// Mixes a new colour with the one behind it.
#[inline(always)]
pub fn blend(mode: u8, back: u16, front: u16) -> u16 {
    const CARRIES: u32 = 1 << 5 | 1 << 15 | 1 << 26;
    let back = spread(back.into());
    let front = spread(front.into());
    let add = |front: u32| {
        let sum = back + front;
        let over = sum & CARRIES;
        sum | (over - (over >> 5))
    };
    let mixed = match mode {
        0 => (back + front) >> 1,
        1 => add(front),
        2 => {
            let difference = (back | CARRIES) - front;
            let fine = difference & CARRIES;
            difference & (fine - (fine >> 5))
        }
        _ => add(front >> 2 & 0x00E0_1C07),
    };
    (mixed & 0x7C1F | mixed >> 16 & 0x3E0) as u16
}

impl Paint {
    /// Picks the row function that only does what this paint needs.
    pub fn row(&self) -> Row {
        macro_rules! pick {
            ($texture:expr, $shade:expr) => {
                match (self.blends, self.checks_mask) {
                    (false, false) => row::<{ $texture }, { $shade }, false, false>,
                    (false, true) => row::<{ $texture }, { $shade }, false, true>,
                    (true, false) => row::<{ $texture }, { $shade }, true, false>,
                    (true, true) => row::<{ $texture }, { $shade }, true, true>,
                }
            };
            ($texture:expr) => {
                match self.shade {
                    shade::FLAT => pick!($texture, shade::FLAT),
                    shade::TINT => pick!($texture, shade::TINT),
                    _ => pick!($texture, shade::SMOOTH),
                }
            };
        }
        match self.texture {
            texture::NONE => match self.shade {
                shade::SMOOTH => pick!(texture::NONE, shade::SMOOTH),
                _ => pick!(texture::NONE, shade::FLAT),
            },
            texture::FOUR_BITS => pick!(texture::FOUR_BITS),
            texture::EIGHT_BITS => pick!(texture::EIGHT_BITS),
            _ => pick!(texture::DIRECT),
        }
    }
}

#[inline(always)]
fn texel<const TEXTURE: u8>(vram: &Vram, clut: &[u16; 256], paint: &Paint, place: [i32; 2]) -> u16 {
    let at = |i: usize| {
        (place[i] >> FRACTION) as u32 & 0xFF & paint.window_keep[i] | paint.window_add[i]
    };
    let (u, v) = (at(0), at(1));
    let word = |column: u32| {
        let x = (paint.page[0] + column) as usize & (WIDTH - 1);
        vram[((paint.page[1] + v) as usize * WIDTH + x) & (PIXELS - 1)]
    };
    match TEXTURE {
        texture::FOUR_BITS => clut[usize::from(word(u >> 2) >> (4 * (u & 3)) & 15)],
        texture::EIGHT_BITS => clut[usize::from(word(u >> 1) >> (8 * (u & 1)) & 255)],
        _ => word(u),
    }
}

/// Draws pixels from `start` on. They have to be inside of video memory.
fn row<const TEXTURE: u8, const SHADE: u8, const BLENDS: bool, const CHECKS: bool>(
    vram: &mut Vram,
    clut: &[u16; 256],
    paint: &Paint,
    start: [i32; 2],
    length: i32,
    mut values: Values,
    step: Values,
) {
    let [x, y] = start;
    let first = y as usize * WIDTH + x as usize;
    let last = first + length as usize;
    if TEXTURE == texture::NONE && SHADE == shade::FLAT && !BLENDS && !CHECKS {
        if let Some(pixels) = vram.get_mut(first..last) {
            pixels.fill(paint.flat | paint.set_mask);
        }
        return;
    }
    let levels: [&[u8; 512]; 4] = std::array::from_fn(|i| {
        &LEVELS[if paint.dithers {
            (y as usize & 3) * 4 + i
        } else {
            16
        }]
    });
    for at in first..last {
        let at = at & (PIXELS - 1);
        let now = values;
        if SHADE == shade::SMOOTH {
            for i in 0..3 {
                values.color[i] = values.color[i].wrapping_add(step.color[i]);
            }
        }
        if TEXTURE != texture::NONE {
            for i in 0..2 {
                values.place[i] = values.place[i].wrapping_add(step.place[i]);
            }
        }
        if CHECKS && vram[at] & MASK != 0 {
            continue;
        }
        let shade_of = |i: usize| (now.color[i] >> FRACTION) as u32 & 0xFF;
        let levels = levels[at & 3];
        let level = |value: u32| u16::from(levels[(value & 511) as usize]);

        let mut mark = 0;
        let mut color = if TEXTURE == texture::NONE {
            if SHADE == shade::SMOOTH {
                level(shade_of(0)) | level(shade_of(1)) << 5 | level(shade_of(2)) << 10
            } else {
                paint.flat
            }
        } else {
            let texel = texel::<TEXTURE>(vram, clut, paint, now.place);
            if texel == 0 {
                continue;
            }
            mark = texel & MASK;
            if SHADE == shade::FLAT {
                texel & !MASK
            } else {
                let texel = u32::from(texel);
                let tinted = |i: usize| level(((texel >> (5 * i) & 31) * shade_of(i)) >> 4);
                tinted(0) | tinted(1) << 5 | tinted(2) << 10
            }
        };
        if BLENDS && (TEXTURE == texture::NONE || mark != 0) {
            color = blend(paint.blend_mode, vram[at], color);
        }
        vram[at] = color | mark | paint.set_mask;
    }
}
