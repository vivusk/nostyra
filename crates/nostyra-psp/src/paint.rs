//! Draws faces into a band of rows, eight dots at a time.
//!
//! A band holds colours with eight bits per channel, whatever the picture in video memory has;
//! what does not fit there is cut off as soon as a dot is written.

// Loops over the lanes of several arrays read better with a number.
#![allow(clippy::needless_range_loop)]

use crate::face::{plane, Face, Plane};
use crate::geometry::{Baked, BAND};
use crate::style::{compare, Blend, ColorTest, Look, Style};
use crate::texture::Texels;

/// Dots that are worked on together.
const LANES: usize = 8;

type Words = [u32; LANES];
type Shorts = [u16; LANES];
type Reals = [f32; LANES];
/// Red, green, blue and alpha.
type Colors = [Shorts; 4];

/// The numbers of the lanes. The compiler must not know them, or else it makes something
/// different of every lane.
struct Steps {
    whole: [u16; LANES],
    real: Reals,
}

impl Steps {
    fn new() -> Self {
        std::hint::black_box(Self {
            whole: [0, 1, 2, 3, 4, 5, 6, 7],
            real: [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
        })
    }
}

/// What the compiler may know of a drawing. Nearly all of them have none of what is rare; for
/// those there are loops of their own that do not ask for it at every group of dots.
mod kind {
    /// Of the texture and of how it is put together with what is there: nothing is known.
    pub const ANY: u8 = 0;
    pub const NONE: u8 = 1;
    /// A texture with the nearest texel, and with four of them.
    pub const HARD: u8 = 2;
    pub const SOFT: u8 = 3;
    /// By the alpha of the new colour, and the same added to all of what is there.
    pub const ALPHA: u8 = 2;
    pub const ADDS: u8 = 3;
}

/// Whether a drawing has nothing of what is rare.
fn is_usual(style: &Style) -> bool {
    let is_usual_look = |look: &Look| look.function == 0 && !look.levels.counts;
    style.depth_range.is_none()
        && style.color_test.is_none()
        && style.logic.is_none()
        && style.dither.is_none()
        && style.fog.is_none()
        && !style.has_shine
        && !style.clears
        && style.look.as_ref().is_none_or(is_usual_look)
}

pub struct Band {
    /// Dots from one row to the next, with some to spare.
    pub wide: usize,
    pub first_row: usize,
    pub colors: Vec<u32>,
    pub depths: Vec<u16>,
    steps: Steps,
    /// Dots that were looked at.
    pub dots: u64,
}

#[inline(always)]
fn lanes<T: Copy + Default, U>(from: &[U; LANES], what: impl Fn(&U) -> T) -> [T; LANES] {
    let mut to = [T::default(); LANES];
    for lane in 0..LANES {
        to[lane] = what(&from[lane]);
    }
    to
}

#[inline(always)]
fn both<T: Copy + Default, U, V>(
    a: &[U; LANES],
    b: &[V; LANES],
    what: impl Fn(&U, &V) -> T,
) -> [T; LANES] {
    let mut to = [T::default(); LANES];
    for lane in 0..LANES {
        to[lane] = what(&a[lane], &b[lane]);
    }
    to
}

#[inline(always)]
fn mask(is: bool) -> u16 {
    0_u16.wrapping_sub(u16::from(is))
}

#[inline(always)]
fn passes(how: u8, a: &Shorts, b: &Shorts) -> Shorts {
    match how {
        compare::NEVER => [0; LANES],
        compare::ALWAYS => [u16::MAX; LANES],
        2 => both(a, b, |a, b| mask(a == b)),
        3 => both(a, b, |a, b| mask(a != b)),
        4 => both(a, b, |a, b| mask(a < b)),
        5 => both(a, b, |a, b| mask(a <= b)),
        6 => both(a, b, |a, b| mask(a > b)),
        _ => both(a, b, |a, b| mask(a >= b)),
    }
}

#[inline(always)]
fn any(mask: &Shorts) -> bool {
    mask.iter().fold(0, |all, lane| all | lane) != 0
}

#[inline(always)]
fn and(a: &Shorts, b: &Shorts) -> Shorts {
    both(a, b, |a, b| a & b)
}

#[inline(always)]
fn choose(mask: &Shorts, a: &Shorts, b: &Shorts) -> Shorts {
    let mut to = [0; LANES];
    for lane in 0..LANES {
        to[lane] = a[lane] & mask[lane] | b[lane] & !mask[lane];
    }
    to
}

#[inline(always)]
fn split(words: &Words) -> Colors {
    [
        lanes(words, |word| (word & 0xFF) as u16),
        lanes(words, |word| (word >> 8 & 0xFF) as u16),
        lanes(words, |word| (word >> 16 & 0xFF) as u16),
        lanes(words, |word| (word >> 24) as u16),
    ]
}

#[inline(always)]
fn unite([red, green, blue, alpha]: &Colors) -> Words {
    let mut words = [0; LANES];
    for lane in 0..LANES {
        words[lane] = u32::from(red[lane])
            | u32::from(green[lane]) << 8
            | u32::from(blue[lane]) << 16
            | u32::from(alpha[lane]) << 24;
    }
    words
}

fn spread(color: u32) -> Colors {
    color.to_le_bytes().map(|channel| [channel.into(); LANES])
}

// How products are rounded was measured for all pairs of numbers in PPSSPP.

/// Two numbers up to 255 as parts of 1.
#[inline(always)]
fn times(a: &Shorts, b: &Shorts) -> Shorts {
    both(a, b, |a, b| (a.wrapping_mul(*b).wrapping_add(*a)) >> 8)
}

/// From `a` to `b`, by a part of 255.
#[inline(always)]
fn mix(a: &Shorts, b: &Shorts, part: &Shorts) -> Shorts {
    let mut to = [0; LANES];
    for lane in 0..LANES {
        let sum = a[lane]
            .wrapping_mul(255 - part[lane])
            .wrapping_add(b[lane].wrapping_mul(part[lane]));
        to[lane] = sum.wrapping_add(255) >> 8;
    }
    to
}

/// The same as `times`, but for what is put together with the picture: both numbers have half
/// a step more, (2a + 1)(2b + 1) / 1024.
#[inline(always)]
fn share(a: &Shorts, b: &Shorts) -> Shorts {
    both(a, b, |a, b| {
        a.wrapping_mul(*b).wrapping_add((a.wrapping_add(*b)) >> 1) >> 8
    })
}

#[inline(always)]
fn plane(plane: &Plane, across: f32, along: f32, steps: &Steps) -> Reals {
    let first = plane.at + plane.down * along + plane.right * across;
    lanes(&steps.real, |step| step * plane.right + first)
}

/// Numbers up to 255.
#[inline(always)]
fn channel(values: &Reals) -> Shorts {
    lanes(values, |value| (*value as i32).clamp(0, 255) as u16)
}

/// Whole numbers that are not larger.
#[inline(always)]
fn floor(values: &Reals) -> [i32; LANES] {
    lanes(values, |value| {
        let whole = *value as i32;
        // Far below of all textures, the smallest number has nothing under it.
        whole.wrapping_sub(i32::from(whole as f32 > *value))
    })
}

#[inline(always)]
fn texel(words: &[u32], x: &[i32; LANES], y: &[i32; LANES], wide_bits: u32) -> Words {
    let mut to = [0; LANES];
    let Some(last) = words.len().checked_sub(1) else {
        return to;
    };
    for lane in 0..LANES {
        // The length is a power of two.
        to[lane] = words[((y[lane] as usize) << wide_bits | x[lane] as usize) & last];
    }
    to
}

#[inline(always)]
fn wrap(places: &[i32; LANES], bits: u32, clamps: bool) -> [i32; LANES] {
    let last = (1_i32 << bits) - 1;
    if clamps {
        lanes(places, |place| (*place).clamp(0, last))
    } else {
        lanes(places, |place| place & last)
    }
}

#[inline(always)]
fn sample(texels: &Texels, look: &Look, is_soft: bool, u: &Reals, v: &Reals) -> Colors {
    let (wide, high) = (texels.wide_bits, texels.high_bits);
    if !is_soft {
        let x = wrap(&floor(u), wide, look.clamps[0]);
        let y = wrap(&floor(v), high, look.clamps[1]);
        return split(&texel(&texels.words, &x, &y, wide));
    }
    // Sixteenths of a texel.
    let u = floor(&lanes(u, |u| u * 16.0 - 8.0));
    let v = floor(&lanes(v, |v| v * 16.0 - 8.0));
    let next = |place: &[i32; LANES]| lanes(place, |place| (place >> 4) + 1);
    let x = wrap(&lanes(&u, |u| u >> 4), wide, look.clamps[0]);
    let y = wrap(&lanes(&v, |v| v >> 4), high, look.clamps[1]);
    let right = wrap(&next(&u), wide, look.clamps[0]);
    let below = wrap(&next(&v), high, look.clamps[1]);
    let (part_x, part_y) = (lanes(&u, |u| *u as u32 & 15), lanes(&v, |v| *v as u32 & 15));
    let words = [
        texel(&texels.words, &x, &y, wide),
        texel(&texels.words, &right, &y, wide),
        texel(&texels.words, &x, &below, wide),
        texel(&texels.words, &right, &below, wide),
    ];
    // First across and then down, and both are rounded down: measured in PPSSPP. Two channels
    // are in each number.
    let mut pairs = [[0_u32; LANES]; 2];
    for lane in 0..LANES {
        let (part_x, part_y) = (part_x[lane], part_y[lane]);
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| words[i][lane]);
        // a * (16 - part) + b * part. Whatever is borrowed from the upper channel comes back.
        let two = |a: u32, b: u32, part: u32| {
            (a << 4).wrapping_add(b.wrapping_sub(a).wrapping_mul(part)) >> 4 & 0xFF_00FF
        };
        let low = |word: u32| word & 0xFF_00FF;
        let high = |word: u32| word >> 8 & 0xFF_00FF;
        let above = two(low(a), low(b), part_x);
        let below = two(low(c), low(d), part_x);
        pairs[0][lane] = two(above, below, part_y);
        let above = two(high(a), high(b), part_x);
        let below = two(high(c), high(d), part_x);
        pairs[1][lane] = two(above, below, part_y);
    }
    [
        lanes(&pairs[0], |pair| (pair & 0xFF) as u16),
        lanes(&pairs[1], |pair| (pair & 0xFF) as u16),
        lanes(&pairs[0], |pair| (pair >> 16) as u16),
        lanes(&pairs[1], |pair| (pair >> 16) as u16),
    ]
}

/// The logarithm to base 2 in sixteenths, nearly: straight between the powers of two.
#[inline(always)]
fn logarithm(value: f32) -> i32 {
    (value.to_bits() >> 19) as i32 - 127 * 16
}

/// Samples the level that is right for each dot. Rules and digits are those of PPSSPP: the
/// steps of the texture before the division, and then the distance.
#[inline(never)]
fn sample_levels(
    texels: &[Texels],
    look: &Look,
    face: &Face,
    covered: &Shorts,
    [u, v, near]: [&Reals; 3],
) -> Colors {
    let how = &look.levels;
    let base = match how.mode {
        0 => {
            let [u, v] = [plane::U, plane::V].map(|which| face.planes[which]);
            let steps = [u.right, u.down, v.right, v.down].map(f32::abs);
            let most = steps.into_iter().fold(0.0, f32::max);
            // These are divided already if the distance is the same everywhere.
            let most = if face.is_even { most * near[0] } else { most };
            Some(logarithm(most))
        }
        2 => Some(16 + logarithm(how.slope.abs())),
        _ => None,
    };
    let levels = lanes(near, |near| {
        how.bias + base.map_or(0, |base| base - logarithm(near.abs()))
    });
    let most = how.most.min(texels.len() as i32 - 1);
    let half = if how.mixes { 0 } else { 8 };
    let choices: [(i32, bool); LANES] = std::array::from_fn(|lane| {
        let level = ((levels[lane] + half) >> 4).clamp(0, most);
        (level, look.is_soft[usize::from(levels[lane] <= 0)])
    });
    let mut to = [[0; LANES]; 4];
    let mut left = *covered;
    while let Some(first) = left.iter().position(|lane| *lane != 0) {
        let (level, is_soft) = choices[first];
        let same: Shorts = std::array::from_fn(|i| left[i] & mask(choices[i] == choices[first]));
        let at = |level: i32| {
            let scale = 1.0 / (1_u32 << level) as f32;
            let (u, v) = (lanes(u, |u| u * scale), lanes(v, |v| v * scale));
            sample(&texels[level as usize], look, is_soft, &u, &v)
        };
        let mut color = at(level);
        if how.mixes && level < most {
            let next = at(level + 1);
            for (color, next) in color.iter_mut().zip(&next) {
                for lane in 0..LANES {
                    let part = if levels[lane] > 0 {
                        levels[lane] as u16 & 15
                    } else {
                        0
                    };
                    color[lane] = (color[lane] * (16 - part) + next[lane] * part) >> 4;
                }
            }
        }
        for (to, color) in to.iter_mut().zip(&color) {
            *to = choose(&same, color, to);
        }
        left = both(&left, &same, |left, same| left & !same);
    }
    to
}

/// The colour of a texture and that of the face.
#[inline(always)]
fn combine(function: u8, look: &Look, texel: &Colors, color: &Colors) -> Colors {
    let mut to = *color;
    let alpha = if look.has_alpha {
        times(&texel[3], &color[3])
    } else {
        color[3]
    };
    match function {
        0 => {
            // Twice as bright before the digits are cut.
            let shift = if look.doubles { 7 } else { 8 };
            for i in 0..3 {
                to[i] = both(&texel[i], &color[i], |a, b| {
                    (a.wrapping_mul(*b).wrapping_add(*a) >> shift).min(255)
                });
            }
            to[3] = alpha;
        }
        1 => {
            for i in 0..3 {
                to[i] = if look.has_alpha {
                    mix(&color[i], &texel[i], &texel[3])
                } else {
                    texel[i]
                };
            }
        }
        2 => {
            let own = spread(look.color);
            for i in 0..3 {
                to[i] = mix(&color[i], &own[i], &texel[i]);
            }
            to[3] = alpha;
        }
        3 => {
            to[..3].copy_from_slice(&texel[..3]);
            if look.has_alpha {
                to[3] = texel[3];
            }
        }
        _ => {
            for i in 0..3 {
                to[i] = both(&texel[i], &color[i], |a, b| (a + b).min(255));
            }
            to[3] = alpha;
        }
    }
    if look.doubles && function > 0 {
        for channel in &mut to[..3] {
            *channel = lanes(channel, |value| (value * 2).min(255));
        }
    }
    to
}

/// A colour multiplied with twice an alpha (`which` 6 and 8), or with what twice an alpha leaves
/// of 1 (7 and 9). Neither is cut: the second goes down to -1.
#[inline(always)]
fn twice(which: u8, color: &Shorts, alphas: [&Shorts; 2]) -> [i16; LANES] {
    let alpha = alphas[usize::from(which >= 8)];
    let mut to = [0; LANES];
    for lane in 0..LANES {
        let part = i32::from(alpha[lane]) * 2;
        let part = if which & 1 == 0 { part } else { 255 - part };
        let size = ((i32::from(color[lane]) * 2 + 1) * (part.abs() * 2 + 1)) >> 10;
        to[lane] = if part < 0 { -size } else { size } as i16;
    }
    to
}

/// What a colour is multiplied with before two of them are put together.
#[inline(always)]
fn factor(which: u8, other: &Shorts, alphas: [&Shorts; 2], fixed: u32) -> Shorts {
    let from = |part: &Shorts| lanes(part, |part| 255 - part);
    match which {
        0 => *other,
        1 => from(other),
        2 => *alphas[0],
        3 => from(alphas[0]),
        4 => *alphas[1],
        5 => from(alphas[1]),
        _ => [fixed as u16 & 0xFF; LANES],
    }
}

/// The most frequent way: as much of the new colour as its alpha says.
#[inline(always)]
fn blend_by_alpha(color: &mut Colors, below: &Colors) {
    let alpha = color[3];
    let rest = lanes(&alpha, |alpha| 255 - alpha);
    for i in 0..3 {
        let (a, b) = (share(&color[i], &alpha), share(&below[i], &rest));
        // Never more than 255.
        color[i] = both(&a, &b, |a, b| a + b);
    }
}

/// Light: as much of the new colour as its alpha says, and all of the old one.
#[inline(always)]
fn add_by_alpha(color: &mut Colors, below: &Colors) {
    let alpha = color[3];
    for i in 0..3 {
        let part = share(&color[i], &alpha);
        color[i] = both(&part, &below[i], |a, b| (a + b).min(255));
    }
}

#[inline(always)]
fn blend(how: &Blend, color: &mut Colors, below: &Colors) {
    let alphas = [&color[3].clone(), &below[3]];
    if (how.how, how.source, how.target) == (0, 2, 3) {
        return blend_by_alpha(color, below);
    }
    for i in 0..3 {
        let part = |which, fixed: u32, other| factor(which, other, alphas, fixed >> (8 * i));
        let share = |which, fixed, color: &Shorts, other| match which {
            6..=9 => twice(which, color, alphas),
            10.. if fixed >> (8 * i) & 0xFF == 0xFF => lanes(color, |color| *color as i16),
            _ => lanes(&share(color, &part(which, fixed, other)), |part| {
                *part as i16
            }),
        };
        let a = share(how.source, how.fixed[0], &color[i], &below[i]);
        let b = share(how.target, how.fixed[1], &below[i], &color[i]);
        color[i] = match how.how {
            0 => both(&a, &b, |a, b| (a + b).clamp(0, 255) as u16),
            1 => both(&a, &b, |a, b| (a - b).clamp(0, 255) as u16),
            2 => both(&a, &b, |a, b| (b - a).clamp(0, 255) as u16),
            3 => both(&color[i], &below[i], |a, b| *a.min(b)),
            4 => both(&color[i], &below[i], |a, b| *a.max(b)),
            5 => both(&color[i], &below[i], |a, b| a.abs_diff(*b)),
            _ => color[i],
        };
    }
}

fn logic(how: u8, a: u32, b: u32) -> u32 {
    match how {
        0 => 0,
        1 => a & b,
        2 => a & !b,
        3 => a,
        4 => !a & b,
        5 => b,
        6 => a ^ b,
        7 => a | b,
        8 => !(a | b),
        9 => !(a ^ b),
        10 => !b,
        11 => a | !b,
        12 => !a,
        13 => !a | b,
        14 => !(a & b),
        _ => u32::MAX,
    }
}

/// What one more is for a stencil with the bits that a format has for it, spread over eight.
const STENCIL_STEPS: [u16; 4] = [0, 0xFF, 0x11, 1];

fn change_stencil(how: u8, old: &Shorts, reference: u16, format: u32) -> Shorts {
    let step = STENCIL_STEPS[format as usize & 3];
    match how {
        1 => [0; LANES],
        2 => [reference; LANES],
        3 => lanes(old, |old| !old & 0xFF),
        4 => lanes(old, |old| (old + step).min(255)),
        5 => lanes(old, |old| old.saturating_sub(step)),
        _ => *old,
    }
}

fn color_test(test: &ColorTest, color: &Colors) -> Shorts {
    let reference = test.reference & test.mask & 0xFF_FFFF;
    let words = unite(color);
    lanes(&words, |word| {
        let is_same = word & test.mask & 0xFF_FFFF == reference;
        mask(match test.how {
            0 => false,
            1 => true,
            2 => is_same,
            _ => !is_same,
        })
    })
}

/// What is left of a colour in a picture with fewer bits.
#[inline(always)]
fn cut(word: u32, format: u32) -> u32 {
    // The upper bits of a channel again at its lower end.
    let again = |keep: u32, shift: u32, low: u32| word & keep | (word & keep) >> shift & low;
    match format {
        0 => again(0xF8_00F8, 5, 0x07_0007) | again(0xFC00, 6, 0x0300),
        1 => again(0xF8_F8F8, 5, 0x07_0707) | ((word >> 31) * 0xFF00_0000),
        2 => again(0xF0F0_F0F0, 4, 0x0F0F_0F0F),
        _ => word,
    }
}

type Row = fn(&mut Band, &Face, &Style, &[Texels], i32, [i32; 2]);

impl Band {
    pub fn new() -> Self {
        Self {
            wide: 0,
            first_row: 0,
            colors: Vec::new(),
            depths: Vec::new(),
            steps: Steps::new(),
            dots: 0,
        }
    }

    pub fn set(&mut self, wide: usize, first_row: usize) {
        self.wide = wide + LANES;
        self.first_row = first_row;
        self.colors.resize(self.wide * BAND, 0);
        self.depths.resize(self.wide * BAND, 0);
    }

    pub fn draw(&mut self, baked: &Baked) {
        for &number in &baked.bins[self.first_row / BAND] {
            let face = &baked.faces[number as usize];
            let style = &baked.draws[face.style as usize].style;
            self.face(face, style);
        }
    }

    fn face(&mut self, face: &Face, style: &Style) {
        let from = face.rows[0].max(self.first_row as i32);
        let to = face.rows[1].min((self.first_row + BAND) as i32);
        let texels = style
            .look
            .as_ref()
            .map_or(&[][..], |look| look.texture.levels());
        let draw = Self::row_for(style, texels);
        let is_fill = style.clears && face.is_plain && style.depth_range.is_none();
        for row in from..to {
            let [from, to] = face.columns(row, &style.clip);
            if from >= to {
                continue;
            }
            self.dots += (to - from) as u64;
            if is_fill {
                self.fill(face, style, row, from as usize..to as usize);
                continue;
            }
            draw(self, face, style, texels, row, [from, to]);
        }
    }

    /// The dots of a row, with a copy of `group` for this kind of drawing.
    fn row<const TEXTURE: u8, const BLEND: u8>(
        &mut self,
        face: &Face,
        style: &Style,
        texels: &[Texels],
        row: i32,
        [from, to]: [i32; 2],
    ) {
        let mut column = from;
        while column < to {
            let count = (to - column).min(LANES as i32) as u16;
            self.group::<TEXTURE, BLEND>(face, style, texels, row, column, count);
            column += LANES as i32;
        }
    }

    fn row_for(style: &Style, texels: &[Texels]) -> Row {
        use kind::{ADDS, ALPHA, ANY, HARD, NONE, SOFT};
        if !is_usual(style) {
            return Self::row::<ANY, ANY>;
        }
        let blend = match &style.blend {
            None => NONE,
            Some(how) if (how.how, how.source, how.target) == (0, 2, 3) => ALPHA,
            Some(how)
                if (how.how, how.source, how.target) == (0, 2, 10)
                    && how.fixed[1] & 0xFF_FFFF == 0xFF_FFFF =>
            {
                ADDS
            }
            Some(_) => ANY,
        };
        let texture = match &style.look {
            Some(look) if !texels.is_empty() => {
                if look.is_soft[0] {
                    SOFT
                } else {
                    HARD
                }
            }
            _ => NONE,
        };
        match (texture, blend) {
            (NONE, NONE) => Self::row::<NONE, NONE>,
            (NONE, ALPHA) => Self::row::<NONE, ALPHA>,
            (NONE, ADDS) => Self::row::<NONE, ADDS>,
            (NONE, _) => Self::row::<NONE, ANY>,
            (HARD, NONE) => Self::row::<HARD, NONE>,
            (HARD, ALPHA) => Self::row::<HARD, ALPHA>,
            (HARD, ADDS) => Self::row::<HARD, ADDS>,
            (HARD, _) => Self::row::<HARD, ANY>,
            (_, NONE) => Self::row::<SOFT, NONE>,
            (_, ALPHA) => Self::row::<SOFT, ALPHA>,
            (_, ADDS) => Self::row::<SOFT, ADDS>,
            _ => Self::row::<SOFT, ANY>,
        }
    }

    fn fill(&mut self, face: &Face, style: &Style, row: i32, columns: std::ops::Range<usize>) {
        let start = (row as usize - self.first_row) * self.wide;
        let columns = start + columns.start..start + columns.end;
        let color = cut(face.color, style.format) & style.mask;
        match style.mask {
            0 => {}
            u32::MAX => self.colors[columns.clone()].fill(color),
            mask => {
                for word in &mut self.colors[columns.clone()] {
                    *word = *word & !mask | color;
                }
            }
        }
        if style.writes_depth {
            self.depths[columns].fill(face.planes[plane::DEPTH].at as u16);
        }
    }

    #[inline(always)]
    fn group<const TEXTURE: u8, const BLEND: u8>(
        &mut self,
        face: &Face,
        style: &Style,
        texels: &[Texels],
        row: i32,
        column: i32,
        count: u16,
    ) {
        // Nothing of what is rare.
        let is_usual = const { TEXTURE != kind::ANY };
        let start = (row as usize - self.first_row) * self.wide + column as usize;
        let across = (column - face.origin[0]) as f32;
        let along = (row - face.origin[1]) as f32;
        let steps = &self.steps;
        let value = |which: usize| plane(&face.planes[which], across, along, steps);
        let Some(depths) = self.depths[start..].first_chunk_mut::<LANES>() else {
            return;
        };
        let Some(words) = self.colors[start..].first_chunk_mut::<LANES>() else {
            return;
        };

        let mut covered = lanes(&steps.whole, |lane| mask(*lane < count));
        let mut depth = [0; LANES];
        let mut near = covered;
        let has_range = !is_usual && style.depth_range.is_some();
        if style.writes_depth || style.depth_test != compare::ALWAYS || has_range {
            depth = lanes(&value(plane::DEPTH), |z| (*z as i32).clamp(0, 65535) as u16);
            if let Some([least, most]) = style.depth_range {
                let is_there = lanes(&depth, |z| mask(least <= *z && *z <= most));
                covered = and(&covered, &is_there);
                if !any(&covered) {
                    return;
                }
            }
            near = and(&covered, &passes(style.depth_test, &depth, depths));
            if !any(&near) && style.stencil.is_none() {
                return;
            }
        }

        let mut color = if face.is_plain {
            spread(face.color)
        } else {
            [0, 1, 2, 3].map(|i| channel(&value(plane::RED + i)))
        };
        let look = if TEXTURE == kind::NONE {
            None
        } else {
            style.look.as_ref()
        };
        if let (Some(look), Some(first)) = (look, texels.first()) {
            let (mut u, mut v) = (value(plane::U), value(plane::V));
            let distance = value(plane::NEAR);
            if !face.is_even {
                let far = lanes(&distance, |near| 1.0 / near);
                u = both(&u, &far, |a, b| a * b);
                v = both(&v, &far, |a, b| a * b);
            }
            let texel = if !is_usual && look.levels.counts {
                sample_levels(texels, look, face, &covered, [&u, &v, &distance])
            } else {
                let is_soft = match TEXTURE {
                    kind::ANY => look.is_soft[0],
                    known => known == kind::SOFT,
                };
                sample(first, look, is_soft, &u, &v)
            };
            color = if is_usual {
                combine(0, look, &texel, &color)
            } else {
                combine(look.function, look, &texel, &color)
            };
        }

        let mut lives = covered;
        if let Some(test) = &style.alpha_test {
            let own = lanes(&color[3], |alpha| alpha & u16::from(test.mask));
            let reference = [u16::from(test.reference & test.mask); LANES];
            lives = and(&lives, &passes(test.how, &own, &reference));
        }
        if let (false, Some(test)) = (is_usual, &style.color_test) {
            lives = and(&lives, &color_test(test, &color));
        }
        let old = *words;
        let below = split(&old);
        let mut writes = and(&lives, &near);
        let mut stencil = color[3];
        if let Some(how) = &style.stencil {
            let bits = u16::from(how.test.mask);
            let own = [u16::from(how.test.reference) & bits; LANES];
            let there = lanes(&below[3], |old| old & bits);
            let holds = passes(how.test.how, &own, &there);
            let [fails, hidden, seen] = how.changes.map(|change| {
                change_stencil(change, &below[3], how.test.reference.into(), style.format)
            });
            stencil = choose(&holds, &choose(&near, &seen, &hidden), &fails);
            writes = and(&writes, &holds);
        }
        if !any(&writes) && style.stencil.is_none() {
            return;
        }

        if !is_usual && style.has_shine {
            for i in 0..3 {
                let shine = channel(&value(plane::SHINE + i));
                color[i] = both(&color[i], &shine, |a, b| (a + b).min(255));
            }
        }
        if let (false, Some(fog)) = (is_usual, style.fog) {
            let part = channel(&value(plane::FOG));
            let fog = spread(fog);
            for i in 0..3 {
                color[i] = mix(&fog[i], &color[i], &part);
            }
        }
        match &style.blend {
            Some(_) if BLEND == kind::ALPHA => blend_by_alpha(&mut color, &below),
            Some(_) if BLEND == kind::ADDS => add_by_alpha(&mut color, &below),
            Some(how) if BLEND == kind::ANY => blend(how, &mut color, &below),
            _ => {}
        }
        if let (false, Some(matrix)) = (is_usual, &style.dither) {
            let line = &matrix[row as usize & 3];
            for channel in &mut color[..3] {
                for lane in 0..LANES {
                    let change = line[(column as usize + lane) & 3];
                    channel[lane] = (channel[lane] as i16 + change).clamp(0, 255) as u16;
                }
            }
        }
        if is_usual || !style.clears {
            color[3] = stencil;
        }
        let mut new = unite(&color);
        if let (false, Some(how)) = (is_usual, style.logic) {
            new = both(&new, &old, |a, b| {
                logic(how, *a, *b) & 0xFF_FFFF | a & 0xFF00_0000
            });
        }
        // The stencil changes even where the colour does not.
        let alpha = if style.stencil.is_some() {
            lives
        } else {
            writes
        };
        for lane in 0..LANES {
            let (color, alpha) = (writes[lane] as i16 as u32, alpha[lane] as i16 as u32);
            let bits = (color & 0xFF_FFFF | alpha & 0xFF00_0000) & style.mask;
            words[lane] = cut(new[lane] & bits | old[lane] & !bits, style.format);
        }
        if style.writes_depth {
            *depths = choose(&writes, &depth, depths);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_reaches_both_ends() {
        for a in [0, 1, 77, 255] {
            for b in [0, 128, 255] {
                assert_eq!(mix(&[a; 8], &[b; 8], &[0; 8]), [a; 8]);
                assert_eq!(mix(&[a; 8], &[b; 8], &[255; 8]), [b; 8]);
            }
            assert_eq!(times(&[a; 8], &[255; 8]), [a; 8]);
            assert_eq!(times(&[a; 8], &[0; 8]), [0; 8]);
        }
    }

    /// Dots of our own programs on PPSSPP: a colour of 83 with an alpha of 255.
    #[test]
    fn twice_an_alpha_goes_past_the_ends() {
        let cases = [
            (0, 6, 10, 0x80, [(7, 169), (38, 185), (100, 216)]),
            (0, 7, 10, 0xFF, [(7, 0), (69, 0), (100, 17)]),
            (1, 6, 7, 0, [(7, 173), (38, 204), (100, 255)]),
            (2, 7, 6, 0, [(7, 97), (38, 159), (100, 255)]),
            (7, 2, 3, 0, [(7, 83), (38, 83), (100, 83)]),
        ];
        for (how, source, target, fixed, dots) in cases {
            let blend_of = Blend {
                how,
                source,
                target,
                fixed: [0, fixed * 0x01_0101],
            };
            for (below, expected) in dots {
                let mut color = spread(0xFF53_5353);
                blend(&blend_of, &mut color, &spread(below * 0x01_0101));
                assert_eq!(
                    color[0], [expected; LANES],
                    "{how} {source} {target} {below}"
                );
            }
        }
    }

    #[test]
    fn cut_colors_survive_video_memory() {
        for word in [0, u32::MAX, 0x1234_5678, 0x89AB_CDEF, 0x7F80_0F70] {
            for format in 0..3 {
                let cut = super::cut(word, format);
                let packed = crate::target::pack(cut, format);
                let alpha = if format == 0 { 0xFF00_0000 } else { 0 };
                assert_eq!(crate::texture::unpack(packed, format), cut | alpha);
            }
        }
    }
}
