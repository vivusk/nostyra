//! The background of mode 4: tiles with 16 colours, scrolling both ways.

use super::sprites::LEFT;
use super::tiles::{all, opaque, planes};
use super::{Blocks, Video8, BACKDROP, IN_FRONT, WIDTH};

impl Video8 {
    /// Returns where names and patterns came from.
    pub(super) fn draw_mode4(&self, line: usize, out: &mut [u8; WIDTH]) -> Blocks {
        let mut background = [0; WIDTH + 8];
        let top_fixed = self.registers[0] & 0x40 != 0 && line < 16;
        let scroll_x = if top_fixed { 0 } else { self.scroll_x };
        let fine = usize::from(scroll_x & 7);
        let first = 32 - usize::from(scroll_x >> 3);
        let tall = self.height() != 192;
        let row_of = |scroll: u8| {
            let y = line + usize::from(scroll);
            if tall {
                y & 0xFF
            } else {
                y % 224
            }
        };
        let map = if tall {
            usize::from(self.registers[2] & 0xC) << 10 | 0x700
        } else {
            usize::from(self.registers[2] & 0xE) << 10
        };
        let rows = [row_of(self.scroll_y), row_of(0)];
        let mut blocks: Blocks = 0;
        let right_fixed = self.registers[0] & 0x80 != 0;
        // Fine scrolling leaves a gap on the left, which shows colour 0.
        for column in 0..32 {
            let y = rows[usize::from(right_fixed && column >= 24)];
            let entry = (map + (y >> 3) * 64 + ((first + column) & 31) * 2) & 0x3FFF;
            blocks |= 1 << (entry >> 8);
            let entry = u16::from_le_bytes([self.vram[entry], self.vram[entry + 1]]);
            let flip = if entry & 0x400 != 0 { 7 } else { 0 };
            let at = usize::from(entry & 0x1FF) * 32 + ((y & 7) ^ flip) * 4;
            blocks |= 1 << (at >> 8);
            let mut pixels = planes(std::array::from_fn(|i| self.vram[at + i]));
            if entry & 0x200 != 0 {
                pixels = pixels.swap_bytes();
            }
            let mut value = pixels;
            if entry & 0x800 != 0 {
                value |= all(0x10);
            }
            if entry & 0x1000 != 0 {
                value |= opaque(pixels) & all(IN_FRONT);
            }
            background[column * 8 + fine..][..8].copy_from_slice(&value.to_le_bytes());
        }
        out.copy_from_slice(&background[..WIDTH]);
        if let Some((sprites, patterns)) = self.sprite_line(line) {
            blocks |= patterns;
            for (pixel, &sprite) in out.iter_mut().zip(&sprites[LEFT..]) {
                if sprite != 0 && *pixel & IN_FRONT == 0 {
                    *pixel = sprite | 0x10;
                }
            }
        }
        for pixel in out.iter_mut() {
            *pixel &= 0x1F;
        }
        if self.registers[0] & 0x20 != 0 {
            out[..8].fill(BACKDROP);
        }
        blocks
    }
}
