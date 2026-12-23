//! Mode 7: one rotated and scaled 1024×1024 background.

use crate::ppu::Ppu;
use crate::ppu_background::Priorities;
use crate::ppu_line::{LayerLine, HALF_MARGIN};

/// Sign-extends a 13-bit register.
fn signed13(value: u16) -> i32 {
    i32::from((value << 3) as i16 >> 3)
}

/// The scroll adders keep only 10 bits plus sign.
fn clip(value: i32) -> i32 {
    if value & 0x2000 != 0 {
        value | !0x3FF
    } else {
        value & 0x3FF
    }
}

impl Ppu {
    /// Draws BG1, or with `extended` BG2 whose colour bit 7 is the priority.
    pub fn draw_mode7(
        &self,
        extended: bool,
        priorities: Priorities,
        line: &mut LayerLine,
        screen_y: u16,
    ) {
        let m7 = &self.mode7;
        let size = u16::from(self.mosaic_size);
        // BG2 takes its vertical mosaic from BG1.
        let mosaic_y = self.backgrounds[0].mosaic;
        let y = if mosaic_y {
            screen_y - (screen_y - 1) % size
        } else {
            screen_y
        };
        let y = i32::from(if m7.settings & 2 != 0 { 255 - y } else { y });
        let (a, b, c, d) = (
            i32::from(m7.a),
            i32::from(m7.b),
            i32::from(m7.c),
            i32::from(m7.d),
        );
        let (center_x, center_y) = (signed13(m7.center_x), signed13(m7.center_y));
        let across = clip(signed13(m7.h_scroll) - center_x);
        let down = clip(signed13(m7.v_scroll) - center_y);
        let mut x = ((a * across) & !63) + ((b * down) & !63) + ((b * y) & !63) + (center_x << 8);
        let mut map_y =
            ((c * across) & !63) + ((d * down) & !63) + ((d * y) & !63) + (center_y << 8);
        let (mut step_x, mut step_y) = (a, c);
        if m7.settings & 1 != 0 {
            x += a * 255;
            map_y += c * 255;
            (step_x, step_y) = (-a, -c);
        }
        let outside = m7.settings >> 6;
        for pixel in 0..256 {
            let (px, py) = (x >> 8, map_y >> 8);
            x += step_x;
            map_y += step_y;
            let mut tile = 0;
            if (px | py) & !0x3FF == 0 || outside < 2 {
                let at = (py >> 3 & 127) << 8 | (px >> 3 & 127) << 1;
                tile = usize::from(self.vram[at as usize]);
            }
            let off_map = outside == 2 && (px | py) & !0x3FF != 0;
            let color = self.vram[tile << 7 | ((py & 7) << 4 | (px & 7) << 1) as usize | 1];
            let (color, high) = if extended {
                (color & 0x7F, usize::from(color >> 7))
            } else {
                (color, 0)
            };
            line.colors[HALF_MARGIN + pixel] = color;
            line.depths[HALF_MARGIN + pixel] = if color == 0 || off_map {
                0
            } else {
                priorities[high]
            };
        }
        if self.backgrounds[usize::from(extended)].mosaic && size > 1 {
            line.apply_mosaic(usize::from(size), 256);
        }
    }
}
