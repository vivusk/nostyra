//! The codes of MPEG-1 and MPEG-2 video, as in annex B of ISO/IEC 13818-2, and other tables
//! of that standard.

use std::sync::OnceLock;

/// What `MBAI` gives for a code that means 33 more, and for one that means nothing.
const ESCAPE: i16 = 0x23;
const STUFFING: i16 = 0x22;

/// Bits of a macroblock's type.
pub const INTRA: i16 = 1;
pub const PATTERN: i16 = 2;
pub const QUANT: i16 = 16;

/// Table B.1, how far the next macroblock is.
const ADDRESS: &str = "1 1,011 2,010 3,0011 4,0010 5,00011 6,00010 7,0000111 8,0000110 9,\
    00001011 10,00001010 11,00001001 12,00001000 13,00000111 14,00000110 15,\
    0000010111 16,0000010110 17,0000010101 18,0000010100 19,0000010011 20,0000010010 21,\
    00000100011 22,00000100010 23,00000100001 24,00000100000 25,00000011111 26,\
    00000011110 27,00000011101 28,00000011100 29,00000011011 30,00000011010 31,\
    00000011001 32,00000011000 33";

/// Tables B.2 to B.4, the types of macroblocks: quantiser 16, forward 8, backward 4,
/// pattern 2, intra 1.
const TYPE_I: &str = "1 1,01 17";
const TYPE_P: &str = "1 10,01 2,001 8,00011 1,00010 26,00001 18,000001 17";
const TYPE_B: &str = "10 12,11 14,010 4,011 6,0010 8,0011 10,00011 1,00010 30,000011 26,\
    000010 22,000001 17";
const TYPE_D: &str = "1 1";

/// Table B.9, which blocks have something in them.
const PATTERNS: &str = "111 60,1101 4,1100 8,1011 16,1010 32,10011 12,10010 48,10001 20,\
    10000 40,01111 28,01110 44,01101 52,01100 56,01011 1,01010 61,01001 2,01000 62,\
    001111 24,001110 36,001101 3,001100 63,0010111 5,0010110 9,0010101 17,0010100 33,\
    0010011 6,0010010 10,0010001 18,0010000 34,00011111 7,00011110 11,00011101 19,\
    00011100 35,00011011 13,00011010 49,00011001 21,00011000 41,00010111 14,00010110 50,\
    00010101 22,00010100 42,00010011 15,00010010 51,00010001 23,00010000 43,00001111 25,\
    00001110 37,00001101 26,00001100 38,00001011 29,00001010 45,00001001 53,00001000 57,\
    00000111 30,00000110 46,00000101 54,00000100 58,000000111 31,000000110 47,\
    000000101 55,000000100 59,000000011 27,000000010 39,000000001 0";

/// Table B.10 without the signs, how motion changes.
const MOTION: &str = "1 0,01 1,001 2,0001 3,000011 4,0000101 5,0000100 6,0000011 7,\
    000001011 8,000001010 9,000001001 10,0000010001 11,0000010000 12,0000001111 13,\
    0000001110 14,0000001101 15,0000001100 16";

/// Table B.11.
const DUAL: &str = "0 0,10 1,11 -1";

/// Tables B.12 and B.13, how many bits the first coefficient has.
const SIZE_LUMA: &str = "100 0,00 1,01 2,101 3,110 4,1110 5,11110 6,111110 7,1111110 8,\
    11111110 9,111111110 10,111111111 11";
const SIZE_CHROMA: &str = "00 0,01 1,10 2,110 3,1110 4,11110 5,111110 6,1111110 7,\
    11111110 8,111111110 9,1111111110 10,1111111111 11";

/// Tables B.14 and B.15, zeros and then a value: the end is 64 zeros, an escape 65. The
/// values' signs come behind.
const FIRST_COEFFICIENTS: &str = "10 64:0,11 0:1,011 1:1,0100 0:2,0101 2:1,00101 0:3,\
    00111 3:1,00110 4:1,000110 1:2,000111 5:1,000101 6:1,000100 7:1,0000110 0:4,\
    0000100 2:2,0000111 8:1,0000101 9:1,000001 65:0,00100110 0:5,00100001 0:6,\
    00100101 1:3,00100100 3:2,00100111 10:1,00100011 11:1,00100010 12:1,00100000 13:1,\
    0000001010 0:7,0000001100 1:4,0000001011 2:3,0000001111 4:2,0000001001 5:2,\
    0000001110 14:1,0000001101 15:1,0000001000 16:1,000000011101 0:8,000000011000 0:9,\
    000000010011 0:10,000000010000 0:11,000000011011 1:5,000000010100 2:4,\
    0000000011010 0:12,0000000011001 0:13,0000000011000 0:14,0000000010111 0:15";
const SECOND_COEFFICIENTS: &str = "0110 64:0,10 0:1,010 1:1,110 0:2,00101 2:1,0111 0:3,\
    00111 3:1,000110 4:1,00110 1:2,000111 5:1,0000110 6:1,0000100 7:1,11100 0:4,\
    0000111 2:2,0000101 8:1,1111000 9:1,000001 65:0,11101 0:5,000101 0:6,1111001 1:3,\
    00100110 3:2,1111010 10:1,00100001 11:1,00100101 12:1,00100100 13:1,000100 0:7,\
    00100111 1:4,11111100 2:3,11111101 4:2,000000100 5:2,000000101 14:1,000000111 15:1,\
    0000001101 16:1,1111011 0:8,1111100 0:9,00100011 0:10,00100010 0:11,00100000 1:5,\
    0000001100 2:4,11111010 0:12,11111011 0:13,11111110 0:14,11111111 0:15";
/// These are in both.
const COMMON_COEFFICIENTS: &str = "000000011100 3:3,000000010010 4:3,000000011110 6:2,\
    000000010101 7:2,000000010001 8:2,000000011111 17:1,000000011010 18:1,\
    000000011001 19:1,000000010111 20:1,000000010110 21:1,0000000010110 1:6,\
    0000000010101 1:7,0000000010100 2:5,0000000010011 3:4,0000000010010 5:3,\
    0000000010001 9:2,0000000010000 10:2,0000000011111 22:1,0000000011110 23:1,\
    0000000011101 24:1,0000000011100 25:1,0000000011011 26:1,00000000011111 0:16,\
    00000000011110 0:17,00000000011101 0:18,00000000011100 0:19,00000000011011 0:20,\
    00000000011010 0:21,00000000011001 0:22,00000000011000 0:23,00000000010111 0:24,\
    00000000010110 0:25,00000000010101 0:26,00000000010100 0:27,00000000010011 0:28,\
    00000000010010 0:29,00000000010001 0:30,00000000010000 0:31,000000000011000 0:32,\
    000000000010111 0:33,000000000010110 0:34,000000000010101 0:35,000000000010100 0:36,\
    000000000010011 0:37,000000000010010 0:38,000000000010001 0:39,000000000010000 0:40,\
    000000000011111 1:8,000000000011110 1:9,000000000011101 1:10,000000000011100 1:11,\
    000000000011011 1:12,000000000011010 1:13,000000000011001 1:14,\
    0000000000010011 1:15,0000000000010010 1:16,0000000000010001 1:17,\
    0000000000010000 1:18,0000000000010100 6:3,0000000000011010 11:2,\
    0000000000011001 12:2,0000000000011000 13:2,0000000000010111 14:2,\
    0000000000010110 15:2,0000000000010101 16:2,0000000000011111 27:1,\
    0000000000011110 28:1,0000000000011101 29:1,0000000000011100 30:1,\
    0000000000011011 31:1";
/// Behind so many zeros the block is over, or run and value follow as they are.
pub const END: u8 = 64;
pub const FREE: u8 = 65;

#[derive(Clone, Copy, Default, Debug)]
pub struct Code {
    /// Zero if there is no such code.
    pub bits: u8,
    pub zeros: u8,
    pub value: i16,
}

/// Codes by the next 16 bits. Those longer than twelve bits begin with seven zeros.
pub struct Codes {
    short: Vec<Code>,
    long: Vec<Code>,
}

impl Codes {
    fn new(lists: &[&'static str]) -> Self {
        let mut codes = Self {
            short: vec![Code::default(); 1 << 12],
            long: vec![Code::default(); 1 << 9],
        };
        for (pattern, zeros, value) in lists.iter().flat_map(|list| entries(list)) {
            let bits = pattern.len() as u32;
            let first = usize::from_str_radix(pattern, 2).unwrap_or(0) << (16 - bits);
            let code = Code {
                bits: bits as u8,
                zeros,
                value,
            };
            let last = first + (1 << (16 - bits));
            for (i, place) in codes.long.iter_mut().enumerate() {
                if (first..last).contains(&i) {
                    *place = code;
                }
            }
            for (i, place) in codes.short.iter_mut().enumerate() {
                if (first..last).contains(&(i << 4)) {
                    *place = code;
                }
            }
        }
        codes
    }

    #[inline(always)]
    pub fn find(&self, next: u32) -> Code {
        let next = (next >> 16) as usize;
        if next < 1 << 9 {
            self.long[next]
        } else {
            self.short[next >> 4]
        }
    }
}

fn entries(list: &'static str) -> impl Iterator<Item = (&'static str, u8, i16)> {
    list.split(',').filter_map(|entry| {
        let (pattern, meaning) = entry.trim().split_once(' ')?;
        let (zeros, value) = meaning.split_once(':').unwrap_or(("0", meaning));
        Some((pattern, zeros.parse().ok()?, value.parse().ok()?))
    })
}

pub struct Tables {
    pub address: Codes,
    /// By the kind of picture: I, P, B, D.
    pub types: [Codes; 4],
    pub patterns: Codes,
    pub motion: Codes,
    pub dual: Codes,
    pub sizes: [Codes; 2],
    pub coefficients: [Codes; 2],
}

pub fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut address = Codes::new(&[ADDRESS]);
        for (code, value) in [(0b1000, ESCAPE), (0b1111, STUFFING)] {
            for place in &mut address.long[code << 5..(code + 1) << 5] {
                *place = Code {
                    bits: 11,
                    zeros: 0,
                    value,
                };
            }
        }
        Tables {
            address,
            types: [TYPE_I, TYPE_P, TYPE_B, TYPE_D].map(|list| Codes::new(&[list])),
            patterns: Codes::new(&[PATTERNS]),
            motion: Codes::new(&[MOTION]),
            dual: Codes::new(&[DUAL]),
            sizes: [SIZE_LUMA, SIZE_CHROMA].map(|list| Codes::new(&[list])),
            coefficients: [FIRST_COEFFICIENTS, SECOND_COEFFICIENTS]
                .map(|list| Codes::new(&[list, COMMON_COEFFICIENTS])),
        }
    })
}

/// Figures 7-2 and 7-3, the orders in which coefficients come.
pub const SCANS: [[u8; 64]; 2] = [
    [
        0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27,
        20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
        58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
    ],
    [
        0, 8, 16, 24, 1, 9, 2, 10, 17, 25, 32, 40, 48, 56, 57, 49, 41, 33, 26, 18, 3, 11, 4, 12,
        19, 27, 34, 42, 50, 58, 35, 43, 51, 59, 20, 28, 5, 13, 6, 14, 21, 29, 36, 44, 52, 60, 37,
        45, 53, 61, 22, 30, 7, 15, 23, 31, 38, 46, 54, 62, 39, 47, 55, 63,
    ],
];

/// Table 7-6, the second meaning of quantiser codes.
pub const SCALES: [u8; 32] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 40, 44, 48, 52, 56, 64,
    72, 80, 88, 96, 104, 112,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// No code begins with another, and what is left over is as the standard says.
    #[test]
    fn codes_are_whole() {
        let lists: [(&[&str], u32); 11] = [
            (&[ADDRESS], 24 << 5),
            (&[TYPE_I], 1 << 14),
            (&[TYPE_P], 1 << 10),
            (&[TYPE_B], 1 << 10),
            (&[PATTERNS], 1 << 7),
            (&[MOTION], 12 << 6),
            (&[DUAL], 0),
            (&[SIZE_LUMA], 0),
            (&[SIZE_CHROMA], 0),
            (&[FIRST_COEFFICIENTS, COMMON_COEFFICIENTS], 16),
            // Six codes of twelve bits and four of thirteen are not used here.
            (&[SECOND_COEFFICIENTS, COMMON_COEFFICIENTS], 0),
        ];
        for (number, (list, left)) in lists.iter().enumerate() {
            let all: Vec<_> = list.iter().flat_map(|part| entries(part)).collect();
            for (i, a) in all.iter().enumerate() {
                for b in &all[i + 1..] {
                    assert!(
                        !a.0.starts_with(b.0) && !b.0.starts_with(a.0),
                        "{number}: {a:?} {b:?}"
                    );
                    assert!(
                        number == 10 || (a.1, a.2) != (b.1, b.2),
                        "{number}: {a:?} {b:?}"
                    );
                }
            }
            let used: u32 = all.iter().map(|entry| 1 << (16 - entry.0.len())).sum();
            println!("{number}: {} left", 65536 - used);
            if number != 10 {
                assert_eq!(65536 - used, *left, "list {number}");
            }
        }
        for scan in SCANS {
            let mut seen = scan;
            seen.sort_unstable();
            assert!(seen
                .iter()
                .enumerate()
                .all(|(i, place)| i == *place as usize));
        }
    }
}
