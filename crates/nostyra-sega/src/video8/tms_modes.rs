//! The modes of the TMS9918: two colours per eight pixels.

use super::sprites::LEFT;
use super::tiles::{all, spread};
use super::{Video8, BACKDROP, FIXED_COLORS, WIDTH};
use crate::system::System;

/// Eight pixels in the two colours of a colour byte.
#[inline]
fn two_colors(bits: u8, colors: u8) -> [u8; 8] {
    let color = |number: u8| all(number | FIXED_COLORS);
    let (front, back) = (color(colors >> 4), color(colors & 0xF));
    let mask = spread(bits) * 0xFF;
    (front & mask | back & !mask).to_le_bytes()
}

impl Video8 {
    pub(super) fn draw_tms(&self, line: usize, out: &mut [u8; WIDTH]) {
        let registers = &self.registers;
        let names = usize::from(registers[2] & 0xF) << 10;
        let (row, y) = (line >> 3, line & 7);
        let name = |column: usize| usize::from(self.vram[(names + row * 32 + column) & 0x3FFF]);
        let patterns = usize::from(registers[4] & 7) << 11;
        let text = registers[1] & 0x10 != 0;
        let multicolor = registers[1] & 8 != 0;
        let bitmap = registers[0] & 2 != 0;
        if text {
            out.fill(BACKDROP);
            for column in 0..40 {
                let tile = self.vram[(names + row * 40 + column) & 0x3FFF];
                let bits = self.vram[(patterns + usize::from(tile) * 8 + y) & 0x3FFF];
                let pixels = two_colors(bits, registers[7]);
                out[8 + column * 6..][..6].copy_from_slice(&pixels[..6]);
            }
        } else {
            for (column, pixels) in out.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                let name = name(column);
                let (bits, colors) = if multicolor {
                    let at = patterns + name * 8 + (row & 3) * 2 + (y >> 2);
                    (0xF0, self.vram[at & 0x3FFF])
                } else if bitmap {
                    let at = (line >> 6) << 11 | name << 3 | y;
                    // Sega's chips ignore the bits that mask the address.
                    let masks = if self.system == System::Sg1000 {
                        0
                    } else {
                        0xFF
                    };
                    let pattern_mask = usize::from((registers[4] | masks) & 3) << 11 | 0x7FF;
                    let color_mask = usize::from((registers[3] | masks) & 0x7F) << 6 | 0x3F;
                    let pattern_base = usize::from(registers[4] & 4) << 11;
                    let color_base = usize::from(registers[3] & 0x80) << 6;
                    (
                        self.vram[pattern_base | at & pattern_mask],
                        self.vram[color_base | at & color_mask],
                    )
                } else {
                    let table = usize::from(registers[3]) << 6;
                    (
                        self.vram[(patterns + name * 8 + y) & 0x3FFF],
                        self.vram[(table + (name >> 3)) & 0x3FFF],
                    )
                };
                pixels.copy_from_slice(&two_colors(bits, colors));
            }
        }
        if !text {
            if let Some(sprites) = self.sprite_line(line) {
                for (pixel, &sprite) in out.iter_mut().zip(&sprites[LEFT..]) {
                    if sprite & 0xF != 0 {
                        *pixel = sprite & 0xF | FIXED_COLORS;
                    }
                }
            }
        }
    }
}
