//! How pictures lie in the graphics chip's own memory: pages of 8 KiB, in them 32 blocks
//! of 256 bytes, in them four columns, in an order of their own for every format.

pub const WORDS: usize = 1 << 20;
pub const PAGES: usize = 512;
pub const BLOCKS: u32 = 1 << 14;

pub const CT32: u32 = 0x00;
pub const CT24: u32 = 0x01;
pub const CT16: u32 = 0x02;
pub const CT16S: u32 = 0x0A;
pub const T8: u32 = 0x13;
pub const T4: u32 = 0x14;
pub const T8H: u32 = 0x1B;
pub const T4HL: u32 = 0x24;
pub const T4HH: u32 = 0x2C;
pub const Z32: u32 = 0x30;
pub const Z24: u32 = 0x31;
pub const Z16: u32 = 0x32;
pub const Z16S: u32 = 0x3A;

/// The format that six bits of a register name. Numbers without a meaning in the manuals
/// are the format without the bit 8: Final Fantasy X reads the picture behind its pause as
/// 9 and has put 24 bits a pixel there. For the rest nothing is known.
pub const fn format_of(number: u32) -> u32 {
    match number {
        CT32 | CT24 | CT16 | CT16S | T8 | T4 | T8H | T4HL | T4HH | Z32 | Z24 | Z16 | Z16S => number,
        _ => match number & !8 {
            other @ (CT24 | T8 | T4 | T4HL | Z32 | Z24) => other,
            _ => CT32,
        },
    }
}

/// The size of a page of a format in pixels, as powers of two.
pub const fn page_shape(format: u32) -> (u32, u32) {
    match format {
        CT16 | CT16S | Z16 | Z16S => (6, 6),
        T8 => (7, 6),
        T4 => (7, 7),
        _ => (6, 5),
    }
}

/// Bits of a pixel, and where they begin in their word if that is always the same.
pub const fn depth(format: u32) -> (u32, u32) {
    match format {
        CT24 | Z24 => (24, 0),
        CT16 | CT16S | Z16 | Z16S => (16, 0),
        T8 => (8, 0),
        T8H => (8, 24),
        T4 => (4, 0),
        T4HL => (4, 24),
        T4HH => (4, 28),
        _ => (32, 0),
    }
}

const fn bit(value: u32, from: u32, to: u32) -> u32 {
    (value >> from & 1) << to
}

/// The block of a pixel in its page.
const fn block(format: u32, x: u32, y: u32) -> u32 {
    let turned = if format >= Z32 { 24 } else { 0 };
    let number = match format {
        CT16 | Z16 => bit(y, 3, 0) | bit(x, 4, 1) | bit(y, 4, 2) | bit(x, 5, 3) | bit(y, 5, 4),
        CT16S | Z16S => bit(y, 3, 0) | bit(x, 4, 1) | bit(y, 5, 2) | bit(y, 4, 3) | bit(x, 5, 4),
        T8 => bit(x, 4, 0) | bit(y, 4, 1) | bit(x, 5, 2) | bit(y, 5, 3) | bit(x, 6, 4),
        T4 => bit(y, 4, 0) | bit(x, 5, 1) | bit(y, 5, 2) | bit(x, 6, 3) | bit(y, 6, 4),
        _ => bit(x, 3, 0) | bit(y, 3, 1) | bit(x, 4, 2) | bit(y, 4, 3) | bit(x, 5, 4),
    };
    number ^ turned
}

/// The word of a pixel in its block, and the bit where the pixel begins.
const fn in_block(format: u32, x: u32, y: u32) -> (u32, u32) {
    let (column_x, line, shift) = match format {
        CT16 | CT16S | Z16 | Z16S => (x & 7, y & 7, (x >> 3 & 1) * 16),
        T8 | T4 => {
            // Every other pair of lines begins in the middle.
            let turned = ((y + 2) >> 2 & 1) * 4;
            let line = (y >> 2 & 3) * 2 + (y & 1);
            let shift = if format == T8 {
                (x >> 3 & 1) * 16 + (y >> 1 & 1) * 8
            } else {
                (x >> 3 & 3) * 8 + (y >> 1 & 1) * 4
            };
            ((x + turned) & 7, line, shift)
        }
        _ => (x & 7, y & 7, depth(format).1),
    };
    let word = column_x & 1 | (line & 1) << 1 | (column_x >> 1) << 2 | (line >> 1) << 4;
    (word, shift)
}

/// The size of a block of a format in pixels, as powers of two.
pub const fn block_shape(format: u32) -> (u32, u32) {
    match format {
        CT16 | CT16S | Z16 | Z16S => (4, 3),
        T8 => (4, 4),
        T4 => (5, 4),
        _ => (3, 3),
    }
}

/// Where each pixel of a block lies: word times 32 plus first bit, 32 pixels a line.
pub fn block_table(format: u32) -> &'static [[u16; 32]; 16] {
    use std::sync::OnceLock;
    static TABLES: [OnceLock<[[u16; 32]; 16]>; 64] = [const { OnceLock::new() }; 64];
    TABLES[format as usize & 63].get_or_init(|| {
        std::array::from_fn(|y| {
            std::array::from_fn(|x| {
                let (word, shift) = in_block(format, x as u32, y as u32);
                (word * 32 + shift) as u16
            })
        })
    })
}

/// Where the colours of a texture lie behind their base: word times 32 plus first bit. The
/// second and the third eight of every 32 are swapped.
pub fn colour_table(format: u32) -> &'static [u32; 256] {
    use std::sync::OnceLock;
    static TABLES: [OnceLock<[u32; 256]>; 16] = [const { OnceLock::new() }; 16];
    TABLES[format as usize & 15].get_or_init(|| {
        std::array::from_fn(|i| {
            let i = i as u32;
            let (x, y) = (i & 7 | i >> 1 & 8, i >> 4 & 14 | i >> 3 & 1);
            let (word, shift) = address(format, 0, 1, x, y);
            word as u32 * 32 + shift
        })
    })
}

/// The number of the block of a pixel, see `address`.
pub const fn block_of(format: u32, base: u32, width: u32, x: u32, y: u32) -> u32 {
    let (page_x, page_y) = page_shape(format);
    let pages = if page_x == 7 { width >> 1 } else { width };
    let page = (y >> page_y) * pages + (x >> page_x);
    (base + page * 32 + block(format, x, y)) & (BLOCKS - 1)
}

/// The word and the first bit of a pixel of a picture that begins at block `base` and is
/// `width` times 64 pixels wide.
pub const fn address(format: u32, base: u32, width: u32, x: u32, y: u32) -> (usize, u32) {
    let block = block_of(format, base, width, x, y);
    let (word, shift) = in_block(format, x, y);
    ((block * 64 + word) as usize, shift)
}

/// A set of pages. The upper eight bits of all words of a page count for themselves:
/// programs keep pictures there while they draw with the other 24.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Pages([u64; PAGES / 32]);

/// Which parts of the words a format uses: the lower 24 bits, the upper eight.
const fn parts(format: u32) -> [bool; 2] {
    match format {
        CT24 | Z24 => [true, false],
        T8H | T4HL | T4HH => [false, true],
        _ => [true, true],
    }
}

impl Pages {
    pub fn add(&mut self, page: u32) {
        self.add_parts(page, [true, true]);
    }

    fn add_parts(&mut self, page: u32, parts: [bool; 2]) {
        let page = page as usize & (PAGES - 1);
        for (part, used) in parts.into_iter().enumerate() {
            self.0[part * (PAGES / 64) + page / 64] |= u64::from(used) << (page % 64);
        }
    }

    pub fn has(&self, page: u32) -> bool {
        let page = page as usize & (PAGES - 1);
        let words = self.0[page / 64] | self.0[PAGES / 64 + page / 64];
        words >> (page % 64) & 1 != 0
    }

    pub fn meets(&self, other: &Self) -> bool {
        self.0.iter().zip(&other.0).any(|(a, b)| a & b != 0)
    }

    pub fn join(&mut self, other: &Self) {
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a |= b;
        }
    }

    /// Takes pages out, both parts of them.
    pub fn remove(&mut self, other: &Self) {
        for i in 0..PAGES / 64 {
            let gone = other.0[i] | other.0[PAGES / 64 + i];
            self.0[i] &= !gone;
            self.0[PAGES / 64 + i] &= !gone;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0 == [0; PAGES / 32]
    }

    /// The pages of a rectangle, right and bottom not included, of a picture.
    pub fn of(format: u32, base: u32, width: u32, [x0, y0, x1, y1]: [u32; 4]) -> Self {
        let mut pages = Self::default();
        if x1 <= x0 || y1 <= y0 {
            return pages;
        }
        let (page_x, page_y) = page_shape(format);
        let across = if page_x == 7 { width >> 1 } else { width };
        // A picture that begins inside of a page reaches into the next one.
        let more = u32::from(base & 31 != 0);
        for y in y0 >> page_y..=(y1 - 1) >> page_y {
            for x in x0 >> page_x..=(x1 - 1) >> page_x {
                let page = (base >> 5) + y * across + x;
                pages.add_parts(page, parts(format));
                if more != 0 {
                    pages.add_parts(page + 1, parts(format));
                }
            }
        }
        pages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_without_a_meaning_is_a_known_format() {
        assert_eq!(format_of(9), CT24);
        assert_eq!(
            [CT16S, Z16S, T8H, T4HH].map(format_of),
            [CT16S, Z16S, T8H, T4HH]
        );
        for number in 0..64 {
            assert_eq!(format_of(format_of(number)), format_of(number));
        }
    }

    #[test]
    fn every_pixel_has_a_place_of_its_own() {
        for format in [CT32, CT16, CT16S, T8, T4, T8H, T4HL, T4HH, Z32, Z16, Z16S] {
            let (x, y) = page_shape(format);
            let mut seen = std::collections::HashSet::new();
            for y in 0..1 << y {
                for x in 0..1 << x {
                    let (word, shift) = address(format, 0, 2, x, y);
                    assert!(word < 2048, "{format:X}");
                    assert!(seen.insert((word, shift)), "{format:X} {x} {y}");
                }
            }
        }
    }

    /// The public how-to of the Linux kit for this console: where a pixel of eight bits
    /// is in a picture of 32 bits.
    #[test]
    fn eight_bits_lie_in_32_as_documented() {
        for y in 0..64u32 {
            for x in 0..128u32 {
                let width = 128;
                let block = (y & !15) * width + (x & !15) * 2;
                let turned = ((y + 2) >> 2 & 1) * 4;
                let line = (((y & !3) >> 1) + (y & 1)) & 7;
                let column = line * width * 2 + ((x + turned) & 7) * 4;
                let byte = (y >> 1 & 1) + (x >> 2 & 2);
                let at = block + column + byte;
                let (word, shift) = address(CT32, 0, 1, at / 4 % 64, at / 256);
                assert_eq!(address(T8, 0, 2, x, y), (word, shift + byte * 8));
            }
        }
    }
}
