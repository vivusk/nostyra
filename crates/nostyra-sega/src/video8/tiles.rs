//! Eight pixels at a time, one per byte; the leftmost is the lowest byte.

/// Spreads the bits of a byte over eight bytes, the highest bit first.
const SPREAD: [u64; 256] = {
    let mut table = [0; 256];
    let mut value = 0;
    while value < 256 {
        let mut bit = 0;
        while bit < 8 {
            if value & 0x80 >> bit != 0 {
                table[value] |= 1 << (bit * 8);
            }
            bit += 1;
        }
        value += 1;
    }
    table
};

const ONES: u64 = 0x0101_0101_0101_0101;

#[inline]
pub(super) fn spread(bits: u8) -> u64 {
    SPREAD[usize::from(bits)]
}

/// A row of a tile with four bits per pixel, each in a byte of its own.
#[inline]
pub(super) fn planes(row: [u8; 4]) -> u64 {
    spread(row[0]) | spread(row[1]) << 1 | spread(row[2]) << 2 | spread(row[3]) << 3
}

/// 0xFF for every pixel that is not 0; pixels have four bits.
#[inline]
pub(super) fn opaque(pixels: u64) -> u64 {
    ((pixels + ONES * 0xF) >> 4 & ONES) * 0xFF
}

/// The same value in all eight pixels.
#[inline]
pub(super) fn all(value: u8) -> u64 {
    ONES * u64::from(value)
}
