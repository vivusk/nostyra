//! Textures, unpacked from video memory to 32 bits per texel, and the store of those that
//! were used lately.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::pvr::{reg, Registers};
use crate::vram::VRAM;

/// Unpacked textures are thrown away when there are more than this many texels (64 MiB).
const MOST: usize = 16 << 20;

/// What decides how a texture looks, besides the memory it lies in.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct Key {
    /// The texture control word.
    control: u32,
    /// Bits of both sizes.
    size: u32,
    /// What is beyond the border: bits 0 and 1 down and across if it stops there, 2 and 3 if
    /// every other copy is flipped.
    border: u32,
    /// Width in memory if that is not the width of the texture.
    stride: u32,
    /// A number for the colours of a palette.
    palette: u64,
}

pub struct Texture {
    /// Alpha, red, green, blue. The largest picture first, then the smaller ones.
    pub texels: Vec<u32>,
    pub levels: Vec<Level>,
    pub wide_bits: u32,
    pub high_bits: u32,
}

/// One size of a texture, with one more texel on every side. So a texel and the ones to the
/// right and below always lie next to each other, whatever happens at the border.
#[derive(Clone, Copy, Default, Debug)]
pub struct Level {
    /// Where the border's first texel is.
    pub first: usize,
    /// Texels from row to row.
    pub stride: usize,
    /// The largest place, across and down. A flipped texture lies there twice.
    pub last: [i32; 2],
    /// Places beyond are limited, not repeated.
    pub stops: [bool; 2],
}

#[derive(Default)]
struct Entry {
    texture: Arc<OnceLock<Texture>>,
    /// The time of the picture it was made for (`Vram::next_time`).
    made_at: u32,
    used_at: u32,
}

/// Shared by all drawing threads.
#[derive(Default)]
pub struct Textures {
    entries: Mutex<HashMap<Key, Entry>>,
}

/// What a texture needs to know of the machine.
pub struct Source<'a> {
    pub vram: &'a [u8; VRAM],
    pub registers: &'a Registers,
    pub palettes: &'a [u64; 64],
    /// When a part of memory was changed last.
    pub changed_at: &'a dyn Fn(usize, usize) -> u32,
    pub now: u32,
}

mod format {
    pub const ARGB1555: u32 = 0;
    pub const ARGB4444: u32 = 2;
    pub const YUV: u32 = 3;
    pub const BUMP: u32 = 4;
    pub const PALETTE_4: u32 = 5;
    pub const PALETTE_8: u32 = 6;
}

/// Whether the texels are angles, see [`crate::bump`].
pub fn is_bump_map(control: u32) -> bool {
    control >> 27 & 7 == format::BUMP
}

impl Key {
    /// `mode` is the TSP instruction, `control` the texture control word.
    pub fn new(mode: u32, control: u32, source: &Source<'_>) -> Self {
        let kind = control >> 27 & 7;
        let bank = control as usize >> 21 & 63;
        let palette = match kind {
            format::PALETTE_4 => source.palettes[bank],
            format::PALETTE_8 => source.palettes[bank & 48..][..16]
                .iter()
                .fold(8, |all, bank| (all ^ bank).wrapping_mul(0x100_0000_01B3)),
            _ => 0,
        };
        let is_paletted = kind == format::PALETTE_4 || kind == format::PALETTE_8;
        let has_stride = !is_paletted && control >> 25 & 3 == 3;
        Self {
            control,
            size: mode & 63,
            border: mode >> 15 & 15,
            stride: if has_stride {
                (source.registers.get(reg::TEXTURE_CONTROL) & 31) * 32
            } else {
                0
            },
            palette,
        }
    }

    fn wide_bits(&self) -> u32 {
        3 + (self.size >> 3)
    }

    fn high_bits(&self) -> u32 {
        // With smaller sizes, a texture is always square.
        if self.has_levels() {
            self.wide_bits()
        } else {
            3 + (self.size & 7)
        }
    }

    fn kind(&self) -> u32 {
        self.control >> 27 & 7
    }

    fn is_paletted(&self) -> bool {
        matches!(self.kind(), format::PALETTE_4 | format::PALETTE_8)
    }

    fn is_packed(&self) -> bool {
        self.control >> 30 & 1 != 0
    }

    fn has_levels(&self) -> bool {
        self.control >> 31 != 0 && !self.is_row_by_row()
    }

    fn is_row_by_row(&self) -> bool {
        !self.is_paletted() && self.control >> 26 & 1 != 0
    }

    /// Where it lies in memory: first byte and the byte behind it.
    fn place(&self) -> (usize, usize) {
        let start = (self.control as usize & 0x1F_FFFF) << 3;
        let start = start & (VRAM - 1);
        let wide = (1 << self.wide_bits()).max(self.stride as usize);
        let texels = wide << self.high_bits();
        let bits = match self.kind() {
            format::PALETTE_4 => 4,
            format::PALETTE_8 => 8,
            _ => 16,
        };
        let size = if self.is_packed() {
            2048 + texels / 4
        } else {
            texels * bits / 8
        };
        let size = if self.has_levels() {
            size + size / 2 + 32
        } else {
            size
        };
        (start, (start + size).min(VRAM))
    }
}

impl Textures {
    fn entries(&self) -> MutexGuard<'_, HashMap<Key, Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self, key: Key, source: &Source<'_>) -> Arc<OnceLock<Texture>> {
        let (from, to) = key.place();
        let changed_at = (source.changed_at)(from, to);
        let texture = {
            let mut entries = self.entries();
            let entry = entries.entry(key).or_default();
            // What has changed since that picture began has its time, too.
            if changed_at >= entry.made_at {
                entry.texture = Arc::default();
                entry.made_at = source.now;
            }
            entry.used_at = source.now;
            Arc::clone(&entry.texture)
        };
        // Others can go on with other textures meanwhile.
        texture.get_or_init(|| unpack(&key, source));
        texture
    }

    /// Makes room between two pictures.
    pub fn clean_up(&self, now: u32) {
        let mut entries = self.entries();
        let size = |entries: &HashMap<Key, Entry>| -> usize {
            let sizes = entries.values().filter_map(|entry| entry.texture.get());
            sizes.map(|texture| texture.texels.len()).sum()
        };
        let mut keeps = 30;
        while size(&entries) > MOST && keeps > 0 {
            keeps /= 2;
            entries.retain(|_, entry| entry.used_at + keeps >= now);
        }
    }

    pub fn clear(&self) {
        self.entries().clear();
    }
}

/// Repeats the upper bits of a colour part below.
pub const fn five(bits: u32) -> u32 {
    let bits = bits & 31;
    bits << 3 | bits >> 2
}
pub const fn six(bits: u32) -> u32 {
    let bits = bits & 63;
    bits << 2 | bits >> 4
}
const fn four(bits: u32) -> u32 {
    (bits & 15) * 0x11
}

pub fn color1555(color: u32) -> u32 {
    let alpha = if color & 0x8000 != 0 { 0xFF << 24 } else { 0 };
    alpha | five(color >> 10) << 16 | five(color >> 5) << 8 | five(color)
}
pub fn color565(color: u32) -> u32 {
    0xFF << 24 | five(color >> 11) << 16 | six(color >> 5) << 8 | five(color)
}
pub fn color4444(color: u32) -> u32 {
    four(color >> 12) << 24 | four(color >> 8) << 16 | four(color >> 4) << 8 | four(color)
}

fn color(kind: u32, color: u32) -> u32 {
    match kind {
        format::ARGB1555 => color1555(color),
        format::ARGB4444 => color4444(color),
        // Two angles, which get colours only with the light of a triangle.
        format::BUMP => color,
        _ => color565(color),
    }
}

fn from_yuv(light: u32, blue: u32, red: u32) -> u32 {
    let (y, u, v) = (light as i32 * 256, blue as i32 - 128, red as i32 - 128);
    let part = |value: i32| (value >> 8).clamp(0, 255) as u32;
    let (r, g, b) = (y + v * 352, y - u * 88 - v * 176, y + u * 440);
    0xFF << 24 | part(r) << 16 | part(g) << 8 | part(b)
}

/// Puts the bits of a number on every second place.
fn spread(value: u32) -> u32 {
    let mut value = value & 0xFFFF;
    value = (value | value << 8) & 0x00FF_00FF;
    value = (value | value << 4) & 0x0F0F_0F0F;
    value = (value | value << 2) & 0x3333_3333;
    (value | value << 1) & 0x5555_5555
}

/// Where a texel is when both coordinates are woven together. The longer side goes on in
/// squares.
fn woven(x: u32, y: u32, wide_bits: u32, high_bits: u32) -> u32 {
    let common = wide_bits.min(high_bits);
    let mask = (1 << common) - 1;
    spread(y & mask) | spread(x & mask) << 1 | (x >> common | y >> common) << (2 * common)
}

fn unpack(key: &Key, source: &Source<'_>) -> Texture {
    let (wide_bits, high_bits) = (key.wide_bits(), key.high_bits());
    let mut texture = Texture {
        texels: Vec::new(),
        levels: Vec::new(),
        wide_bits,
        high_bits,
    };
    let start = (key.control as usize & 0x1F_FFFF) << 3;
    let mut plain = Vec::new();
    if !key.has_levels() {
        let bits = [wide_bits, high_bits];
        unpack_level(key, source, start, bits, &mut plain);
        texture.add_level(key, &plain, bits);
        return texture;
    }
    // The smallest one comes first in memory, behind some space.
    for bits in (0..=wide_bits).rev() {
        // Texels of all smaller ones.
        let before = ((1_usize << (2 * bits)) - 1) / 3;
        let at = if key.is_packed() {
            before.div_ceil(4)
        } else {
            match key.kind() {
                format::PALETTE_4 => (before + 3).div_ceil(2),
                format::PALETTE_8 => before + 3,
                _ => (before + 3) * 2,
            }
        };
        plain.clear();
        unpack_level(key, source, start + at, [bits; 2], &mut plain);
        texture.add_level(key, &plain, [bits; 2]);
    }
    texture
}

impl Texture {
    fn add_level(&mut self, key: &Key, plain: &[u32], bits: [u32; 2]) {
        let stops = [1, 0].map(|bit| key.border >> bit & 1 != 0);
        let flips = [0, 1].map(|axis| key.border >> (3 - axis) & 1 != 0 && !stops[axis]);
        let size = bits.map(|bits| 1_usize << bits);
        let whole = [0, 1].map(|axis| size[axis] << u32::from(flips[axis]));
        // The texel at a place that counts from the border.
        let texel = |axis: usize, place: usize| {
            if stops[axis] {
                place.saturating_sub(1).min(size[axis] - 1)
            } else {
                let place = (place + whole[axis] - 1) % whole[axis];
                place.min(2 * size[axis] - 1 - place)
            }
        };
        let columns: Vec<usize> = (0..whole[0] + 2).map(|x| texel(0, x)).collect();
        self.levels.push(Level {
            first: self.texels.len(),
            stride: whole[0] + 2,
            last: whole.map(|size| size as i32 - 1),
            stops,
        });
        self.texels.reserve((whole[0] + 2) * (whole[1] + 2));
        for y in 0..whole[1] + 2 {
            let row = &plain[texel(1, y) << bits[0]..][..size[0]];
            self.texels.extend(columns.iter().map(|&x| row[x]));
        }
    }
}

/// Unpacks one size. With packed textures, `at` leaves out the book of patterns.
fn unpack_level(
    key: &Key,
    source: &Source<'_>,
    at: usize,
    [wide_bits, high_bits]: [u32; 2],
    texels: &mut Vec<u32>,
) {
    let vram = source.vram;
    let byte = |place: usize| u32::from(vram[place & (VRAM - 1)]);
    let half = |place: usize| byte(place) | byte(place + 1) << 8;
    let (wide, high) = (1_u32 << wide_bits, 1_u32 << high_bits);
    let kind = key.kind();
    let first = texels.len();
    texels.resize(first + (wide * high) as usize, 0);
    let rows = texels[first..].chunks_exact_mut(wide as usize);
    // The raw texel at a place, with 16 bits.
    let book = (key.control as usize & 0x1F_FFFF) << 3;
    let stride = if key.stride > 0 { key.stride } else { wide };
    let raw = |x: u32, y: u32| -> u32 {
        if key.is_packed() {
            let pattern = if wide_bits == 0 {
                byte(at + 2048)
            } else if key.is_row_by_row() {
                byte(at + 2048 + (y / 2 * (stride / 2) + x / 2) as usize)
            } else {
                byte(at + 2048 + woven(x / 2, y / 2, wide_bits - 1, high_bits - 1) as usize)
            };
            half(book + (pattern * 8 + (x & 1) * 4 + (y & 1) * 2) as usize)
        } else if key.is_row_by_row() {
            half(at + ((y * stride + x) * 2) as usize)
        } else {
            half(at + woven(x, y, wide_bits, high_bits) as usize * 2)
        }
    };
    match kind {
        format::PALETTE_4 | format::PALETTE_8 => {
            let bank = key.control >> 21 & 63;
            let form = source.registers.get(reg::PALETTE_FORMAT) & 3;
            let entry = |index: u32| {
                let value = source.registers.get(reg::PALETTE + (index & 1023) * 4);
                if form == 3 {
                    value
                } else {
                    color(form, value)
                }
            };
            for (y, row) in (0..).zip(rows) {
                for (x, texel) in (0..).zip(row) {
                    let place = woven(x, y, wide_bits, high_bits) as usize;
                    *texel = if kind == format::PALETTE_4 {
                        let pair = byte(at + place / 2);
                        entry(bank << 4 | pair >> (4 * (place & 1)) & 15)
                    } else {
                        entry((bank & 48) << 4 | byte(at + place))
                    };
                }
            }
        }
        format::YUV => {
            for (y, row) in (0..).zip(rows) {
                for (x, pair) in (0..).step_by(2).zip(row.chunks_mut(2)) {
                    let (left, right) = (raw(x, y), raw(x + 1, y));
                    for (texel, dot) in pair.iter_mut().zip([left, right]) {
                        *texel = from_yuv(dot >> 8, left & 0xFF, right & 0xFF);
                    }
                }
            }
        }
        _ => {
            for (y, row) in (0..).zip(rows) {
                for (x, texel) in (0..).zip(row) {
                    *texel = color(kind, raw(x, y));
                }
            }
        }
    }
}
