//! Bitplane decoding: eight pixels at a time inside one `u64`.

/// `SPREAD[b]` has bit 7-n of `b` in byte n: one bitplane of eight pixels.
const SPREAD: [u64; 256] = {
    let mut table = [0u64; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut pixel = 0;
        while pixel < 8 {
            if byte >> (7 - pixel) & 1 != 0 {
                table[byte] |= 1 << (pixel * 8);
            }
            pixel += 1;
        }
        byte += 1;
    }
    table
};

/// Decodes one row of a tile with `DEPTH` bitplanes into eight colour numbers, leftmost
/// pixel in the lowest byte.
#[inline(always)]
pub fn tile_row<const DEPTH: usize>(vram: &[u8; 0x1_0000], at: u16, flip: bool) -> u64 {
    let mut pixels = 0;
    let mut plane = 0;
    while plane < DEPTH {
        // Planes come in pairs, 16 bytes apart.
        let address = at.wrapping_add((plane / 2 * 16 + plane % 2) as u16);
        pixels |= SPREAD[usize::from(vram[usize::from(address)])] << plane;
        plane += 1;
    }
    if flip {
        pixels.swap_bytes()
    } else {
        pixels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_flips_a_row() {
        let mut vram = Box::new([0u8; 0x1_0000]);
        vram[0] = 0b1000_0001;
        vram[1] = 0b1100_0000;
        let row = tile_row::<2>(&vram, 0, false);
        assert_eq!(row.to_le_bytes(), [3, 2, 0, 0, 0, 0, 0, 1]);
        assert_eq!(
            tile_row::<2>(&vram, 0, true).to_le_bytes(),
            [1, 0, 0, 0, 0, 0, 2, 3]
        );
    }
}
