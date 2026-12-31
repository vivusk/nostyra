//! Texture memory: loading, tiles and the way from a texel to a colour.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::memory::Ram;
use crate::rdp_outline::Area;
use crate::rdp_pipeline::Image;
use crate::save_state::fields;

const TMEM: usize = 4096;
/// Tiles with more texels than this are read directly.
const DECODED: usize = 8192;

/// How one coordinate finds its texel.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Axis {
    pub clamp: bool,
    pub mirror: bool,
    pub mask: u32,
    pub shift: u32,
    /// Borders in quarters of a texel.
    pub low: i32,
    pub high: i32,
}

impl Axis {
    fn from_bits(bits: u32) -> Self {
        Self {
            clamp: bits >> 9 & 1 != 0,
            mirror: bits >> 8 & 1 != 0,
            mask: (bits >> 4 & 15).min(10),
            shift: bits & 15,
            low: 0,
            high: 0,
        }
    }

    /// Whether coordinates outside of the tile stay at its border.
    pub fn is_clamped(&self) -> bool {
        self.clamp || self.mask == 0
    }

    /// The last texel, counted from the first.
    pub fn last(&self) -> i32 {
        ((self.high >> 2) - (self.low >> 2)) & 0x3FF
    }

    /// How many texels a coordinate can reach.
    fn length(&self) -> usize {
        let clamped = self.last() as usize + 1;
        match (self.is_clamped(), self.mask) {
            (true, 0) => clamped,
            (true, mask) => clamped.min(1 << mask),
            (false, mask) => 1 << mask,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Tile {
    pub format: u32,
    pub size: u32,
    /// In words of 64 bits.
    pub line: u32,
    pub address: u32,
    pub palette: u32,
    pub s: Axis,
    pub t: Axis,
}

impl Tile {
    pub fn is_yuv(&self) -> bool {
        self.format == 1
    }

    pub fn from_command(word: u64) -> Self {
        Self {
            format: (word >> 53 & 7) as u32,
            size: (word >> 51 & 3) as u32,
            line: (word >> 41 & 0x1FF) as u32,
            address: (word >> 32 & 0x1FF) as u32,
            palette: (word >> 20 & 15) as u32,
            s: Axis::from_bits(word as u32 & 0x3FF),
            t: Axis::from_bits(word as u32 >> 10 & 0x3FF),
        }
    }
}

/// Where a texture comes from.
pub struct Source {
    pub first: u32,
    /// Where the last row begins.
    pub last: u32,
    pub rows: u32,
    /// Per row, in steps of `per_word`: what 64 bits of texture memory are made of.
    pub bytes: u32,
    pub per_word: u32,
    /// The time it takes, in cycles of the RCP.
    pub work: u64,
}

impl Source {
    pub fn area(&self) -> Area {
        // Texels that lie across the borders of words are read from the word before on.
        let start = self.first & !7;
        Area {
            start,
            length: self.last - start + self.bytes + 8,
        }
    }
}

fn texel_address(image: &Image, x: u32, y: u32) -> u32 {
    image.address + ((y * image.width + x) << image.size >> 1)
}

/// Texels of 32 bits and YUV take two bytes in each half of the texture memory.
fn per_word(image: &Image, is_yuv: bool) -> u32 {
    if image.size == 3 || is_yuv {
        16
    } else {
        8
    }
}

/// A row of texels without borders, for the command "load block".
pub fn block_source(word: u64, image: &Image, is_yuv: bool) -> Option<Source> {
    let field = |low: u32| (word >> low & 0xFFF) as u32;
    let (left, top, right) = (field(44), field(32), field(12));
    let texels = right.wrapping_sub(left).wrapping_add(1) & 0xFFF;
    if texels > 2048 {
        return None;
    }
    let per_word = per_word(image, is_yuv);
    let bytes = (texels << image.size)
        .div_ceil(2)
        .next_multiple_of(per_word);
    let first = texel_address(image, left, top);
    Some(Source {
        first,
        last: first,
        rows: 1,
        bytes,
        per_word,
        work: (bytes / 4).into(),
    })
}

/// A rectangle, for the command "load tile".
pub fn tile_source(word: u64, image: &Image, is_yuv: bool) -> Option<Source> {
    let field = |low: u32| (word >> low & 0xFFF) as u32 >> 2;
    let (left, top, right, bottom) = (field(44), field(32), field(12), field(0));
    if right < left || bottom < top {
        return None;
    }
    let per_word = per_word(image, is_yuv);
    let bytes = ((right - left + 1) << image.size)
        .div_ceil(2)
        .next_multiple_of(per_word);
    let rows = bottom - top + 1;
    Some(Source {
        first: texel_address(image, left, top),
        last: texel_address(image, left, bottom),
        rows,
        bytes,
        per_word,
        work: u64::from(bytes / 4 + 8) * u64::from(rows),
    })
}

/// Colours of 16 bits, for the command "load palette".
pub fn palette_source(word: u64, image: &Image) -> Source {
    let field = |low: u32| (word >> low & 0xFFF) as u32;
    let (left, top, right) = (field(44), field(32) >> 2, field(12));
    let first = image.address + (top * image.width + (left >> 2)) * 2;
    Source {
        first,
        last: first,
        rows: 1,
        bytes: ((right >> 2) + 1).saturating_sub(left >> 2) * 2,
        per_word: 8,
        work: u64::from(right.saturating_sub(left)) / 4,
    }
}

/// The colours of a tile, as red, green, blue, alpha from the lowest byte on.
pub struct Decoded {
    tile: Tile,
    generation: u64,
    pub width: usize,
    pub height: usize,
    pub texels: Vec<u32>,
}

pub struct Textures {
    /// In the order of the console.
    pub memory: Box<[u8; TMEM]>,
    pub tiles: [Tile; 8],
    pub has_palettes: bool,
    /// The colours of palettes are intensity and alpha.
    pub palettes_are_ia: bool,
    /// Counts changes, to know which decoded tiles are still good.
    generation: u64,
    decoded: [Decoded; 8],
}

impl Textures {
    pub fn new() -> Self {
        Self {
            memory: crate::memory::zeroed(),
            tiles: [Tile::default(); 8],
            has_palettes: false,
            palettes_are_ia: false,
            generation: 1,
            decoded: std::array::from_fn(|_| Decoded {
                tile: Tile::default(),
                generation: 0,
                width: 1,
                height: 1,
                texels: vec![0],
            }),
        }
    }

    pub fn set_palettes(&mut self, on: bool, are_ia: bool) {
        if (self.has_palettes, self.palettes_are_ia) != (on, are_ia) {
            self.has_palettes = on;
            self.palettes_are_ia = are_ia;
            self.generation += 1;
        }
    }

    pub fn set_tile(&mut self, index: usize, tile: Tile) {
        let old = self.tiles[index];
        self.tiles[index] = tile;
        // The borders are set by another command.
        self.tiles[index].s.low = old.s.low;
        self.tiles[index].s.high = old.s.high;
        self.tiles[index].t.low = old.t.low;
        self.tiles[index].t.high = old.t.high;
    }

    pub fn set_size(&mut self, word: u64) {
        let field = |low: u32| (word >> low & 0xFFF) as i32;
        let tile = &mut self.tiles[(word >> 24 & 7) as usize];
        (tile.s.low, tile.t.low) = (field(44), field(32));
        (tile.s.high, tile.t.high) = (field(12), field(0));
    }

    /// Copies a row of `count` bytes. `swap` is for odd rows, whose halves of 64 bits
    /// change places.
    fn load_row(
        &mut self,
        ram: &Ram,
        from: u32,
        to: usize,
        count: usize,
        (size, is_yuv): (u32, bool),
        swap: bool,
    ) {
        let swap = if swap { 4 } else { 0 };
        if is_yuv {
            // U and V go to the lower half, the brightness of both pixels to the upper one.
            for n in 0..count / 4 {
                let [u, y0, v, y1] = ram.read32_anywhere(from + n as u32 * 4).to_be_bytes();
                let at = ((to + n * 2) ^ swap) & 0x7FE;
                self.memory[at..at + 2].copy_from_slice(&[u, v]);
                self.memory[at | 0x800..(at | 0x800) + 2].copy_from_slice(&[y0, y1]);
            }
            return;
        }
        if size == 3 {
            // Red and green go to the lower half, blue and alpha to the upper one.
            for n in 0..count / 4 {
                let texel = ram.read32(from + n as u32 * 4).to_be_bytes();
                let at = ((to + n * 2) ^ swap) & 0x7FE;
                self.memory[at..at + 2].copy_from_slice(&texel[..2]);
                self.memory[at | 0x800..(at | 0x800) + 2].copy_from_slice(&texel[2..]);
            }
            return;
        }
        for n in (0..count).step_by(4) {
            let word = ram.read32_anywhere(from + n as u32);
            let at = ((to + n) ^ swap) & 0xFFC;
            self.memory[at..at + 4].copy_from_slice(&word.to_be_bytes());
        }
    }

    pub fn load_block(&mut self, word: u64, image: &Image, ram: &Ram) -> u64 {
        self.set_size(word);
        self.generation += 1;
        let tile = self.tiles[(word >> 24 & 7) as usize];
        let Some(source) = block_source(word, image, tile.is_yuv()) else {
            return 0;
        };
        // The step is for eight bytes of RAM, however many places they go to.
        let step = (word & 0xFFF) as u32 * source.per_word / 8;
        let mut line = 0;
        for n in 0..source.bytes / source.per_word {
            let to = (tile.address + n) as usize * 8;
            let odd = line >> 11 & 1 != 0;
            self.load_row(
                ram,
                source.first + n * source.per_word,
                to,
                source.per_word as usize,
                (image.size, tile.is_yuv()),
                odd,
            );
            line += step;
        }
        source.work
    }

    pub fn load_tile(&mut self, word: u64, image: &Image, ram: &Ram) -> u64 {
        self.set_size(word);
        self.generation += 1;
        let tile = self.tiles[(word >> 24 & 7) as usize];
        let Some(source) = tile_source(word, image, tile.is_yuv()) else {
            return 0;
        };
        let (left, top) = ((word >> 46 & 0x3FF) as u32, (word >> 34 & 0x3FF) as u32);
        for row in 0..source.rows {
            let from = texel_address(image, left, top + row);
            let to = (tile.address + tile.line * row) as usize * 8;
            let kind = (image.size, tile.is_yuv());
            self.load_row(ram, from, to, source.bytes as usize, kind, row & 1 != 0);
        }
        source.work
    }

    pub fn load_palette(&mut self, word: u64, image: &Image, ram: &Ram) -> u64 {
        self.set_size(word);
        self.generation += 1;
        let source = palette_source(word, image);
        let tile = self.tiles[(word >> 24 & 7) as usize];
        for n in 0..source.bytes / 2 {
            let colour = ram.read16(source.first + n * 2).to_be_bytes();
            let at = ((tile.address + n) as usize * 8) & (TMEM - 1);
            for copy in self.memory[at..at + 8].as_chunks_mut::<2>().0 {
                copy.copy_from_slice(&colour);
            }
        }
        source.work
    }

    fn half(&self, at: usize) -> u16 {
        let at = at & (TMEM - 2);
        u16::from_be_bytes([self.memory[at], self.memory[at + 1]])
    }

    /// The 16 bits that copy mode writes for a texel.
    pub fn raw(&self, tile: &Tile, s: usize, t: usize) -> u16 {
        self.raw_of(tile, self.has_palettes, s, t)
    }

    #[inline(always)]
    fn raw_of(&self, tile: &Tile, has_palettes: bool, s: usize, t: usize) -> u16 {
        let line = (tile.address + tile.line * t as u32) as usize * 8;
        let swap = if t & 1 != 0 { 4 } else { 0 };
        let index = match tile.size {
            0 => {
                let byte = self.memory[((line + s / 2) ^ swap) & (TMEM - 1)];
                let texel = if s & 1 == 0 { byte >> 4 } else { byte & 15 };
                if !has_palettes {
                    return u16::from(texel * 0x11) * 0x101;
                }
                tile.palette as usize * 16 + usize::from(texel)
            }
            1 => {
                let byte = self.memory[((line + s) ^ swap) & (TMEM - 1)];
                if !has_palettes {
                    return u16::from(byte) * 0x101;
                }
                byte.into()
            }
            _ => {
                let half = self.half((line + s * 2) ^ swap);
                if !has_palettes {
                    return half;
                }
                usize::from(half >> 8)
            }
        };
        self.half(0x800 + index * 8)
    }

    #[inline(always)]
    fn texel(&self, tile: &Tile, has_palettes: bool, s: usize, t: usize) -> u32 {
        let raw = self.raw_of(tile, has_palettes, s, t);
        let grey = |i: u32, a: u32| (i * 0x01_0101) | (a << 24);
        let ia16 = |raw: u16| grey(u32::from(raw >> 8), u32::from(raw & 0xFF));
        if has_palettes {
            return if self.palettes_are_ia {
                ia16(raw)
            } else {
                rgba16(raw)
            };
        }
        let byte = u32::from(raw & 0xFF);
        match (tile.format, tile.size) {
            (_, 3) => {
                let line = (tile.address + tile.line * t as u32) as usize * 8;
                let at = ((line + s * 2) ^ if t & 1 != 0 { 4 } else { 0 }) & 0x7FE;
                let [r, g] = self.half(at).to_be_bytes();
                let [b, a] = self.half(at | 0x800).to_be_bytes();
                u32::from_le_bytes([r, g, b, a])
            }
            (1, _) => {
                let line = (tile.address + tile.line * t as u32) as usize * 8;
                let swap = if t & 1 != 0 { 4 } else { 0 };
                let [u, v] = self.half(((line + (s & !1)) ^ swap) & 0x7FE).to_be_bytes();
                let y = self.memory[((line + s) ^ swap) & 0x7FF | 0x800];
                u32::from_le_bytes([u, v, y, y])
            }
            (3, 2) => ia16(raw),
            (_, 2) => rgba16(raw),
            (3, 1) => grey((byte >> 4) * 0x11, (byte & 15) * 0x11),
            (3, 0) => {
                let i = byte >> 1 & 7;
                grey(i << 5 | i << 2 | i >> 1, (byte & 1) * 255)
            }
            _ => grey(byte, byte),
        }
    }

    /// All colours of a tile. The compiler knows their size, and whether they are numbers in a
    /// palette: that is not asked for every one.
    fn fill<const SIZE: u32, const HAS_PALETTES: bool>(
        &self,
        tile: &Tile,
        [width, height]: [usize; 2],
        texels: &mut Vec<u32>,
    ) {
        let tile = Tile {
            size: SIZE,
            ..*tile
        };
        for t in 0..height {
            texels.extend((0..width).map(|s| self.texel(&tile, HAS_PALETTES, s, t)));
        }
    }

    /// The colours of a tile, or `None` if it is too large for that.
    pub fn decoded(&mut self, index: usize) -> Option<&Decoded> {
        let mut tile = self.tiles[index];
        let (width, height) = (tile.s.length(), tile.t.length());
        if width * height > DECODED {
            return None;
        }
        // Only what makes a difference here.
        for axis in [&mut tile.s, &mut tile.t] {
            *axis = Axis::default();
        }
        let old = &self.decoded[index];
        let is_good = old.generation == self.generation
            && old.tile == tile
            && (old.width, old.height) == (width, height);
        if !is_good {
            let mut texels = std::mem::take(&mut self.decoded[index].texels);
            texels.clear();
            let fill = match (tile.size, self.has_palettes) {
                (0, false) => Self::fill::<0, false>,
                (0, true) => Self::fill::<0, true>,
                (1, false) => Self::fill::<1, false>,
                (1, true) => Self::fill::<1, true>,
                (2, false) => Self::fill::<2, false>,
                (2, true) => Self::fill::<2, true>,
                (_, false) => Self::fill::<3, false>,
                (_, true) => Self::fill::<3, true>,
            };
            fill(self, &tile, [width, height], &mut texels);
            self.decoded[index] = Decoded {
                tile,
                generation: self.generation,
                width,
                height,
                texels,
            };
        }
        Some(&self.decoded[index])
    }

    /// What `decoded` gave for this tile.
    pub fn last_decoded(&self, index: usize) -> &Decoded {
        &self.decoded[index]
    }

    /// One texel of a tile that is too large to be decoded.
    pub fn single(&self, index: usize, s: usize, t: usize) -> u32 {
        self.texel(&self.tiles[index], self.has_palettes, s, t)
    }
}

nostyra_core_kit::state_fields!(Axis: clamp, mirror, mask, shift, low, high);
nostyra_core_kit::state_fields!(Tile: format, size, line, address, palette, s, t);

impl StateItem for Textures {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(&mut self.memory[..]);
        fields!(codec, self, tiles, has_palettes, palettes_are_ia);
        if codec.is_loading() {
            for tile in &mut self.tiles {
                tile.format &= 7;
                tile.size &= 3;
                tile.line &= 0x1FF;
                tile.address &= 0x1FF;
                tile.palette &= 15;
                for axis in [&mut tile.s, &mut tile.t] {
                    axis.mask = axis.mask.min(10);
                    axis.shift &= 15;
                    axis.low &= 0xFFF;
                    axis.high &= 0xFFF;
                }
            }
            self.generation += 1;
        }
    }
}

fn rgba16(raw: u16) -> u32 {
    let raw = u32::from(raw);
    let five = |shift: u32| {
        let value = raw >> shift & 31;
        value << 3 | value >> 2
    };
    five(11) | five(6) << 8 | five(1) << 16 | ((raw & 1) * 255) << 24
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block has no rows of its own: a count that goes up with every eight bytes of RAM
    /// says which ones are odd.
    #[test]
    fn a_block_ends_up_like_the_same_rows_loaded_one_by_one() {
        let mut ram = Ram::new();
        for n in 0..1024 {
            ram.write32(n * 4, n.wrapping_mul(0x9E37_79B9));
        }
        let rgba = 0;
        let yuv = 1;
        for (format, size, bytes_per_row) in [(rgba, 2, 64), (rgba, 3, 128), (yuv, 2, 64)] {
            let image = Image {
                address: 0,
                size,
                width: 32,
            };
            let load = |command: fn(&mut Textures, u64, &Image, &Ram) -> u64, word: u64| {
                let mut textures = Textures::new();
                textures.tiles[7].format = format;
                textures.tiles[7].size = size;
                textures.tiles[7].line = if format == yuv { 4 } else { 8 };
                command(&mut textures, word, &image, &ram);
                textures.memory
            };
            let step = 2048 / (bytes_per_row / 8);
            let block = load(Textures::load_block, 7 << 24 | 1023 << 12 | step);
            let rows = load(Textures::load_tile, 7 << 24 | 31 << 14 | 31 << 2);
            assert!(block == rows, "format {format}, size {size}");
        }
    }

    /// Decoding all of a tile knows its size beforehand, looking up one texel does not.
    #[test]
    fn a_decoded_tile_has_the_same_texels_as_one_by_one() {
        let mut textures = Textures::new();
        for (at, byte) in textures.memory.iter_mut().enumerate() {
            *byte = ((at as u32 + 1).wrapping_mul(0x9E37_79B9) >> 24) as u8;
        }
        let axis = Axis {
            mask: 4,
            ..Axis::default()
        };
        for number in 0..5 << 4 {
            let (format, size) = (number >> 4, number >> 2 & 3);
            textures.set_palettes(number & 1 != 0, number & 2 != 0);
            textures.set_tile(
                0,
                Tile {
                    format,
                    size,
                    line: 4,
                    address: 3,
                    palette: 5,
                    s: axis,
                    t: axis,
                },
            );
            let decoded = textures.decoded(0).expect("it is small");
            let (width, height) = (decoded.width, decoded.height);
            let all = decoded.texels.clone();
            assert_eq!(all.len(), width * height);
            for (at, texel) in all.iter().enumerate() {
                let single = textures.single(0, at % width, at / width);
                assert_eq!(*texel, single, "format {format}, size {size}, texel {at}");
            }
        }
    }
}
