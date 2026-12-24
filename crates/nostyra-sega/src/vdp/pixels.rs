//! Eight pixels at a time in one number, the leftmost one in the lowest byte.
//!
//! A pixel is a colour number of six bits, 0 if transparent. [`FRONT`] says that it has
//! priority; [`RAISED`] that a tile with priority covers the place, even where it is
//! transparent, which matters for shadows.

pub(super) const FRONT: u8 = 0x40;
pub(super) const RAISED: u8 = 0x80;

/// The same byte for all pixels.
#[inline]
pub(super) const fn all(byte: u8) -> u64 {
    byte as u64 * 0x0101_0101_0101_0101
}

/// 0xFF for pixels whose lowest bit is set, 0 for others; no other bits may be set.
#[inline]
fn widen(ones: u64) -> u64 {
    (ones << 8).wrapping_sub(ones)
}

/// 0xFF where one of the lower four bits is set.
#[inline]
pub(super) fn opaque(pixels: u64) -> u64 {
    widen(((pixels & all(0x0F)) + all(0x7F)) >> 7 & all(1))
}

/// 0xFF where bit `BIT` is set.
#[inline]
pub(super) fn with_bit<const BIT: u8>(pixels: u64) -> u64 {
    widen(pixels >> BIT & all(1))
}

/// Eight colours of four bits, the leftmost on top, to pixels.
#[inline]
pub(super) fn spread(row: u32, flipped: bool) -> u64 {
    let mut pixels = u64::from(row);
    pixels = (pixels | pixels << 16) & 0x0000_FFFF_0000_FFFF;
    pixels = (pixels | pixels << 8) & 0x00FF_00FF_00FF_00FF;
    pixels = (pixels | pixels << 4) & all(0x0F);
    // No branch: nothing tells beforehand which tiles are flipped.
    let keep = u64::from(flipped).wrapping_neg();
    pixels & keep | pixels.swap_bytes() & !keep
}

/// A plane on another one, both with [`FRONT`] and [`RAISED`] in all pixels of a tile with
/// priority. What is transparent in both becomes 0, but may stay raised.
#[inline]
pub(super) fn merge(over: u64, under: u64) -> u64 {
    let filled = opaque(under);
    let shown = opaque(over) & (with_bit::<6>(over) | !(with_bit::<6>(under) & filled));
    let pixels = over & shown | under & filled & !shown;
    pixels & all(0x7F) | (over | under) & all(RAISED)
}

/// Sprites on the background; both are 0 where they are transparent.
#[inline]
pub(super) fn cover(sprites: u64, under: u64) -> u64 {
    let shown = opaque(sprites) & (with_bit::<6>(sprites) | !with_bit::<6>(under));
    sprites & shown | under & !shown
}

#[inline]
pub(super) fn load(line: &[u8], at: usize) -> u64 {
    line[at..]
        .first_chunk()
        .map_or(0, |b| u64::from_le_bytes(*b))
}

#[inline]
pub(super) fn save(line: &mut [u8], at: usize, pixels: u64) {
    if let Some(place) = line[at..].first_chunk_mut() {
        *place = pixels.to_le_bytes();
    }
}
