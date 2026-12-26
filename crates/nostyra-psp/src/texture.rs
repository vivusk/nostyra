//! Textures, unpacked to one word per texel: red in the lowest byte, then green, blue, alpha.

use std::sync::{Mutex, OnceLock, PoisonError};

/// How texels lie in memory.
pub mod format {
    pub const C565: u32 = 0;
    pub const C5551: u32 = 1;
    pub const C4444: u32 = 2;
    pub const INDEX4: u32 = 4;
    pub const INDEX32: u32 = 7;
    pub const DXT1: u32 = 8;
    pub const DXT5: u32 = 10;
}

pub const MOST_LEVELS: usize = 8;
/// Bytes of a palette.
pub const PALETTE: usize = 1024;

/// The colours that a texture can find with its indices, if it has any.
pub fn colors(palette: &[u8; PALETTE], format: u32, mode: u32) -> Vec<u32> {
    let count = match format {
        // A shift takes more than the lowest entries for something else.
        format::INDEX4 if mode >> 2 & 31 == 0 => 16,
        format::INDEX4..=format::INDEX32 => 256,
        _ => return Vec::new(),
    };
    let first = (mode >> 16 & 31) << 4;
    let color = |i: u32| {
        let at = (i | first) as usize;
        if mode & 3 == 3 {
            let at = at % 256 * 4;
            let bytes = &palette[at..at + 4];
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        } else {
            let at = at % 512 * 2;
            unpack(
                u16::from_le_bytes([palette[at], palette[at + 1]]).into(),
                mode,
            )
        }
    };
    (0..count).map(color).collect()
}

#[inline(always)]
pub fn from_565(color: u32) -> u32 {
    let (red, green, blue) = (color & 31, color >> 5 & 63, color >> 11 & 31);
    (red << 3 | red >> 2)
        | (green << 2 | green >> 4) << 8
        | (blue << 3 | blue >> 2) << 16
        | 0xFF00_0000
}

#[inline(always)]
pub fn from_5551(color: u32) -> u32 {
    let (red, green, blue) = (color & 31, color >> 5 & 31, color >> 10 & 31);
    (red << 3 | red >> 2)
        | (green << 3 | green >> 2) << 8
        | (blue << 3 | blue >> 2) << 16
        | ((color >> 15 & 1) * 0xFF00_0000)
}

#[inline(always)]
pub fn from_4444(color: u32) -> u32 {
    let spread = color & 15 | (color & 0xF0) << 4 | (color & 0xF00) << 8 | (color & 0xF000) << 12;
    spread * 17
}

pub fn unpack(color: u32, format: u32) -> u32 {
    match format & 3 {
        format::C565 => from_565(color),
        format::C5551 => from_5551(color),
        format::C4444 => from_4444(color),
        _ => color,
    }
}

/// One size of a texture in memory.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct Level {
    pub address: u32,
    /// Texels from one line to the next.
    pub stride: u32,
    pub wide_bits: u32,
    pub high_bits: u32,
}

/// Bits per texel.
pub fn bits(format: u32) -> usize {
    match format {
        0..=2 | 6 | 9 | 10 => {
            if format >= 9 {
                8
            } else {
                16
            }
        }
        3 | 7 => 32,
        4 | 8 => 4,
        _ => 8,
    }
}

impl Level {
    /// Bytes from one line to the next.
    pub fn line(&self, format: u32) -> usize {
        self.stride as usize * bits(format) / 8
    }

    /// How many bytes its texels take.
    pub fn bytes(&self, format: u32, is_swizzled: bool) -> usize {
        let high = 1_usize << self.high_bits;
        if format >= format::DXT1 {
            return self.stride as usize / 4 * high.div_ceil(4) * if format == 8 { 8 } else { 16 };
        }
        if is_swizzled {
            self.line(format).next_multiple_of(16) * high.next_multiple_of(8)
        } else {
            let wide = (1_usize << self.wide_bits) * bits(format) / 8;
            self.line(format) * (high - 1) + wide.max(1)
        }
    }
}

/// Everything that decides how a texture looks, but for the memory it is in.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub format: u32,
    pub is_swizzled: bool,
    pub levels: [Level; MOST_LEVELS],
    pub count: usize,
    /// How an index finds its colour, and a number for all the colours.
    pub palette_mode: u32,
    pub palette: u64,
}

/// One unpacked size.
#[derive(Default)]
pub struct Texels {
    pub words: Vec<u32>,
    pub wide_bits: u32,
    pub high_bits: u32,
}

/// What it is unpacked from: the bytes of each size.
pub type Source = Vec<Vec<u8>>;

pub struct Texture {
    pub key: Key,
    colors: Vec<u32>,
    source: Mutex<Source>,
    levels: OnceLock<Vec<Texels>>,
}

impl Key {
    /// How many texels it has, or takes the room of: rows may be much longer than wide.
    pub fn texels(&self) -> usize {
        let levels = self.levels.iter().take(self.count);
        let texels = levels.map(|level| {
            let bytes = level.bytes(self.format, self.is_swizzled);
            (bytes / 4).max(1 << (level.wide_bits + level.high_bits))
        });
        texels.sum()
    }
}

impl Texture {
    pub fn new(key: Key, colors: Vec<u32>, source: Source) -> Self {
        Self {
            key,
            colors,
            source: Mutex::new(source),
            levels: OnceLock::new(),
        }
    }

    /// The sizes. Whoever needs them first unpacks them.
    pub fn levels(&self) -> &[Texels] {
        self.levels.get_or_init(|| {
            let mut source = self.source.lock().unwrap_or_else(PoisonError::into_inner);
            self.unpack(&std::mem::take(&mut *source))
        })
    }

    /// For textures that lie where something is still being drawn: the bytes come later.
    pub fn complete(&self, source: Source) {
        *self.source.lock().unwrap_or_else(PoisonError::into_inner) = source;
    }

    fn unpack(&self, source: &Source) -> Vec<Texels> {
        let levels = self.key.levels.iter().zip(source).take(self.key.count);
        levels
            .map(|(level, bytes)| self.unpack_level(level, bytes))
            .collect()
    }

    fn unpack_level(&self, level: &Level, bytes: &[u8]) -> Texels {
        let format = self.key.format;
        let (wide, high) = (1_usize << level.wide_bits, 1_usize << level.high_bits);
        let mut words = vec![0; wide * high];
        if format >= format::DXT1 {
            unpack_blocks(&mut words, wide, level.stride as usize, bytes, format);
        } else {
            let line = level.line(format);
            let used = (wide * bits(format)).div_ceil(8).min(line.max(1));
            let mut buffer = vec![0; used.next_multiple_of(16)];
            for (y, row) in words.chunks_exact_mut(wide).enumerate() {
                let source = if self.key.is_swizzled {
                    let pitch = line.next_multiple_of(16);
                    let start = y / 8 * pitch * 8 + y % 8 * 16;
                    for (i, part) in buffer.as_chunks_mut::<16>().0.iter_mut().enumerate() {
                        match bytes.get(start + i * 128..start + i * 128 + 16) {
                            Some(piece) => part.copy_from_slice(piece),
                            None => part.fill(0),
                        }
                    }
                    &buffer[..]
                } else {
                    let start = (y * line).min(bytes.len());
                    &bytes[start..(start + used).min(bytes.len())]
                };
                self.unpack_line(row, source);
            }
        }
        Texels {
            words,
            wide_bits: level.wide_bits,
            high_bits: level.high_bits,
        }
    }

    fn unpack_line(&self, row: &mut [u32], bytes: &[u8]) {
        let mode = self.key.palette_mode;
        let short = |bytes: &[u8]| u32::from(u16::from_le_bytes([bytes[0], bytes[1]]));
        let word = |bytes: &[u8]| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let color = |index: u32| {
            let place = index >> (mode >> 2 & 31) & (mode >> 8 & 0xFF);
            self.colors.get(place as usize).copied().unwrap_or(0)
        };
        match self.key.format {
            4 => {
                for (pair, byte) in row.chunks_mut(2).zip(bytes) {
                    pair[0] = color(u32::from(byte & 15));
                    if let Some(second) = pair.get_mut(1) {
                        *second = color(u32::from(byte >> 4));
                    }
                }
            }
            5 => {
                for (texel, byte) in row.iter_mut().zip(bytes) {
                    *texel = color((*byte).into());
                }
            }
            6 => {
                for (texel, bytes) in row.iter_mut().zip(bytes.as_chunks::<2>().0) {
                    *texel = color(short(bytes));
                }
            }
            7 => {
                for (texel, bytes) in row.iter_mut().zip(bytes.as_chunks::<4>().0) {
                    *texel = color(word(bytes));
                }
            }
            3 => {
                for (texel, bytes) in row.iter_mut().zip(bytes.as_chunks::<4>().0) {
                    *texel = word(bytes);
                }
            }
            format => {
                for (texel, bytes) in row.iter_mut().zip(bytes.as_chunks::<2>().0) {
                    *texel = unpack(short(bytes), format);
                }
            }
        }
    }
}

/// Blocks of 4x4 texels. The PSP has the indices in front of the colours.
fn unpack_blocks(words: &mut [u32], wide: usize, stride: usize, bytes: &[u8], format: u32) {
    let size = if format == format::DXT1 { 8 } else { 16 };
    let per_line = (stride / 4).max(1);
    let high = words.len() / wide;
    for block_y in 0..high.div_ceil(4) {
        for block_x in 0..wide.div_ceil(4).min(per_line) {
            let at = (block_y * per_line + block_x) * size;
            let Some(block) = bytes.get(at..at + size) else {
                return;
            };
            let short = |at: usize| u32::from(u16::from_le_bytes([block[at], block[at + 1]]));
            let indices = short(0) | short(2) << 16;
            let palette = block_colors(short(4), short(6), format == format::DXT1);
            let alphas = block_alphas(block, format);
            for y in 0..4 {
                for x in 0..4 {
                    let i = y * 4 + x;
                    let (x, y) = (block_x * 4 + x, block_y * 4 + y);
                    if x >= wide || y >= high {
                        continue;
                    }
                    let mut color = palette[(indices >> (2 * i) & 3) as usize];
                    if let Some(alphas) = &alphas {
                        color = color & 0xFF_FFFF | u32::from(alphas[i]) << 24;
                    }
                    words[y * wide + x] = color;
                }
            }
        }
    }
}

fn block_colors(first: u32, second: u32, may_have_holes: bool) -> [u32; 4] {
    // Red and blue are the other way around here.
    let swapped = |color: u32| from_565(color >> 11 & 31 | color & 0x7E0 | (color & 31) << 11);
    let (a, b) = (swapped(first), swapped(second));
    let mix = |x: u32, y: u32, sum: u32| {
        let channel = |at: u32| ((a >> at & 0xFF) * x + (b >> at & 0xFF) * y) / sum;
        channel(0) | channel(8) << 8 | channel(16) << 16 | 0xFF00_0000
    };
    if first > second || !may_have_holes {
        [a, b, mix(2, 1, 3), mix(1, 2, 3)]
    } else {
        [a, b, mix(1, 1, 2), 0]
    }
}

fn block_alphas(block: &[u8], format: u32) -> Option<[u8; 16]> {
    match format {
        format::DXT1 => None,
        format::DXT5 => {
            let mut bits = [0; 8];
            bits[..6].copy_from_slice(&block[8..14]);
            let bits = u64::from_le_bytes(bits);
            let (a, b) = (u32::from(block[14]), u32::from(block[15]));
            Some(std::array::from_fn(|i| {
                let index = (bits >> (3 * i) & 7) as u32;
                (match index {
                    0 => a,
                    1 => b,
                    i if a > b => ((8 - i) * a + (i - 1) * b) / 7,
                    6 => 0,
                    7 => 255,
                    i => ((6 - i) * a + (i - 1) * b) / 5,
                }) as u8
            }))
        }
        _ => Some(std::array::from_fn(|i| {
            (block[8 + i / 2] >> (4 * (i % 2)) & 15) * 17
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_colors_reach_both_ends() {
        for (format, color) in [(0, 0xFFFF), (1, 0xFFFF), (2, 0xFFFF)] {
            assert_eq!(unpack(color, format), u32::MAX);
        }
        assert_eq!(
            [0, 1, 2].map(|format| unpack(0, format)),
            [0xFF00_0000, 0, 0]
        );
        assert_eq!(from_4444(0x1234), 0x1122_3344);
    }

    fn texture(format: u32, is_swizzled: bool, stride: u32, bytes: Vec<u8>) -> Texture {
        let mut levels = [Level::default(); MOST_LEVELS];
        levels[0] = Level {
            address: 0,
            stride,
            wide_bits: 5,
            high_bits: 3,
        };
        let key = Key {
            format,
            is_swizzled,
            levels,
            count: 1,
            palette_mode: 0xFF03,
            palette: 0,
        };
        let palette = std::array::from_fn(|i| if i % 4 == 0 { (i / 4) as u8 } else { 0 });
        Texture::new(key, colors(&palette, format, 0xFF03), vec![bytes])
    }

    #[test]
    fn swizzled_texels_find_their_place() {
        // 32 bytes per line: two blocks of 16 bytes and 8 lines.
        let plain: Vec<u8> = (0..=255).collect();
        let mut swizzled = vec![0; 256];
        for (i, &byte) in plain.iter().enumerate() {
            let (x, y) = (i % 32, i / 32);
            swizzled[x / 16 * 128 + y * 16 + x % 16] = byte;
        }
        let expected: Vec<u32> = (0..256).collect();
        assert_eq!(texture(5, false, 32, plain).levels()[0].words, expected);
        assert_eq!(texture(5, true, 32, swizzled).levels()[0].words, expected);
    }
}
