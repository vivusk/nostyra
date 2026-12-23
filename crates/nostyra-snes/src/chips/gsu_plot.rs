//! GSU pixel plotting into SNES tile format.

use crate::chips::gsu::{Gsu, Memory};
use crate::memory_map::{MEMORY_SIZE, SRAM_AT};
use crate::state_codec::state_fields;

/// CMODE bits.
const PLOT_TRANSPARENT: u8 = 0x01;
const DITHER: u8 = 0x02;
const HIGH_NIBBLE: u8 = 0x04;
const FREEZE_HIGH: u8 = 0x08;
const SPRITE_LAYOUT: u8 = 0x10;

/// Eight pixels of a tile row collected before they go to RAM.
#[derive(Clone, Copy, Default)]
pub struct PixelCache {
    /// Position: Y in bits 5-12, tile column in bits 0-4.
    offset: u16,
    /// Pixels present, rightmost in bit 0.
    filled: u8,
    /// One byte per bitplane, laid out like `filled`.
    planes: u64,
}

state_fields!(PixelCache: offset, filled, planes);

impl Gsu {
    /// COLOR and GETC.
    pub(super) fn set_color(&mut self, value: u8) {
        let value = if self.plot_options & HIGH_NIBBLE != 0 {
            value & 0xF0 | value >> 4
        } else {
            value
        };
        let frozen = if self.plot_options & FREEZE_HIGH != 0 {
            0xF0
        } else {
            0
        };
        self.color = self.color & frozen | value & !frozen;
    }

    fn bits_per_pixel(&self) -> usize {
        [2, 4, 4, 8][usize::from(self.screen_mode & 3)]
    }

    #[inline(always)]
    pub(super) fn plot(&mut self, memory: &mut Memory) {
        let (x, y) = (self.r[1] as u8, self.r[2] as u8);
        self.r[1] = self.r[1].wrapping_add(1);
        let full_color = self.screen_mode & 3 == 3;
        let mut color = self.color;
        // Transparency looks at the colour before dithering picks one of its halves.
        if self.plot_options & PLOT_TRANSPARENT == 0 {
            let whole = full_color && self.plot_options & FREEZE_HIGH == 0;
            if color & if whole { 0xFF } else { 0x0F } == 0 {
                return;
            }
        }
        if self.plot_options & DITHER != 0 && !full_color {
            if (x ^ y) & 1 != 0 {
                color >>= 4;
            }
            color &= 0x0F;
        }
        let offset = u16::from(y) << 5 | u16::from(x >> 3);
        if offset != self.pixels[0].offset {
            self.shift_pixels(memory);
            self.pixels[0].offset = offset;
        }
        let shift = 7 - (x & 7);
        let spread = spread_bits(color);
        let cache = &mut self.pixels[0];
        cache.planes = cache.planes & !(0x0101_0101_0101_0101 << shift) | spread << shift;
        cache.filled |= 1 << shift;
        if cache.filled == 0xFF {
            self.shift_pixels(memory);
        }
    }

    fn shift_pixels(&mut self, memory: &mut Memory) {
        self.flush_pixels(memory, 1);
        self.pixels[1] = self.pixels[0];
        self.pixels[0].filled = 0;
    }

    fn flush_pixels(&mut self, memory: &mut Memory, index: usize) {
        let cache = self.pixels[index];
        if cache.filled == 0 {
            return;
        }
        self.pixels[index].filled = 0;
        let row = self.row_address(cache.offset);
        let mask = cache.filled;
        for plane in 0..self.bits_per_pixel() {
            let at = self.plane_address(row, plane);
            let new = (cache.planes >> (plane * 8)) as u8 & mask;
            // A partly filled row must be read before it is written back.
            let cost = if mask == 0xFF { 1 } else { 2 };
            self.wait_for_ram();
            self.clock += self.access * (cost - 1);
            self.ram_ready = self.clock + self.access;
            memory[at] = memory[at] & !mask | new;
        }
    }

    /// RPIX: the colour of the pixel at R1, R2; also empties the pixel caches.
    pub(super) fn read_pixel(&mut self, memory: &mut Memory) -> u16 {
        self.flush_pixels(memory, 1);
        self.flush_pixels(memory, 0);
        let (x, y) = (self.r[1] as u8, self.r[2] as u8);
        let row = self.row_address(u16::from(y) << 5 | u16::from(x >> 3));
        self.wait_for_ram();
        (0..self.bits_per_pixel()).fold(0, |color, plane| {
            self.clock += self.access;
            let byte = memory[self.plane_address(row, plane)];
            color | u16::from(byte >> (7 - (x & 7)) & 1) << plane
        })
    }

    /// RAM offset of a tile row in the bitmap.
    fn row_address(&self, offset: u16) -> usize {
        let (column, y) = (usize::from(offset & 31), usize::from(offset >> 5));
        let row = y >> 3;
        let height = self.screen_mode >> 2 & 1 | self.screen_mode >> 4 & 2;
        let sprites = self.plot_options & SPRITE_LAYOUT != 0;
        let tile = match if sprites { 3 } else { height } {
            0 => column * 16 + row,
            1 => column * 20 + row,
            2 => column * 24 + row,
            // Four 128x128 quarters, the way sprite tiles are numbered.
            _ => (row & 16) << 5 | (column & 16) << 4 | (row & 15) << 4 | column & 15,
        };
        tile * self.bits_per_pixel() * 8 + (usize::from(self.screen_base) << 10) + (y & 7) * 2
    }

    #[inline(always)]
    fn plane_address(&self, row: usize, plane: usize) -> usize {
        let offset = row + plane / 2 * 16 + plane % 2;
        (SRAM_AT + (offset & self.ram_mask)) & (MEMORY_SIZE - 1)
    }
}

/// Puts bit N of a colour into bit 0 of byte N.
#[inline(always)]
fn spread_bits(color: u8) -> u64 {
    // Copies seven bits apart never overlap; the eighth bit would, so it goes separately.
    u64::from(color & 0x7F).wrapping_mul(0x0002_0408_1020_4081) & 0x0101_0101_0101_0101
        | u64::from(color >> 7) << 56
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_colour_bits_over_the_planes() {
        for color in 0..=255u8 {
            let expected =
                (0..8).fold(0, |all, bit| all | u64::from(color >> bit & 1) << (bit * 8));
            assert_eq!(spread_bits(color), expected);
        }
    }
}
