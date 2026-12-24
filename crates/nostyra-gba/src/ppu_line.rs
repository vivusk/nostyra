//! Puts a line together.
//!
//! A pixel of a layer is one 16-bit number: its colour's index (bits 0 to 8, sprites from 256
//! on), "half transparent sprite" (bit 9), and its rank (bits 10 to 14), which grows with
//! the priority. A transparent pixel is 0, and so is the backdrop. Laying one layer over
//! another is then one maximum per pixel.

use crate::console::{Console, HEIGHT, WIDTH};
use crate::memory::{PALETTE, VRAM};
use crate::ppu::{Registers, FORCED_BLANK, SPRITES_ON};
use crate::ppu_backgrounds::{draw_affine, draw_bitmap, draw_text, Direct};

pub type Row = [u16; WIDTH];

pub const HALF_TRANSPARENT: u16 = 0x200;
pub const RANK: u16 = 0x7C00;
const RANK_BITS: u32 = 10;

/// The rank of a background's pixels, as it lies in a pixel.
pub fn background_rank(index: usize, priority: u16) -> u16 {
    (1 + (3 - priority) * 5 + (3 - index as u16)) << RANK_BITS
}

/// The rank of sprites.
pub fn sprite_rank(priority: u16) -> u16 {
    (1 + (3 - priority) * 5 + 4) << RANK_BITS
}

const SPRITES: u16 = 0x10;
const BACKDROP: u16 = 0x20;

/// The bit that a rank has in the blend and window registers.
const LAYERS: [u16; 32] = {
    let mut layers = [BACKDROP; 32];
    let mut rank = 1;
    while rank <= 20 {
        let place = (rank - 1) % 5;
        layers[rank] = if place == 4 { SPRITES } else { 8 >> place };
        rank += 1;
    }
    layers
};

fn layer(pixel: u16) -> u16 {
    LAYERS[usize::from(pixel >> RANK_BITS & 31)]
}

/// The two uppermost layers so far.
struct Stack {
    top: Row,
    second: Row,
}

impl Stack {
    #[inline(always)]
    fn add(&mut self, row: &Row, needs_second: bool) {
        if needs_second {
            for ((top, second), &new) in self.top.iter_mut().zip(&mut self.second).zip(row) {
                *second = (*second).max(new.min(*top));
                *top = (*top).max(new);
            }
        } else {
            for (top, &new) in self.top.iter_mut().zip(row) {
                *top = (*top).max(new);
            }
        }
    }
}

/// Whether a line (or column) lies in a window. Its ends may be the wrong way round: then
/// it goes on over the edge.
fn is_between(at: usize, range: u16) -> bool {
    let (start, end) = (usize::from(range >> 8), usize::from(range & 0xFF));
    if start <= end {
        (start..end).contains(&at)
    } else {
        at >= start || at < end
    }
}

/// What the windows let through at each pixel: bits as in WININ. `None` if no window is on.
fn window_masks(r: &Registers, line: usize, sprite_window: &[bool; WIDTH]) -> Option<[u8; WIDTH]> {
    if r.control >> 13 == 0 {
        return None;
    }
    let [outside, by_sprites] = r.window_out.to_le_bytes();
    let mut masks = [outside; WIDTH];
    if r.control >> 15 != 0 {
        for (mask, &inside) in masks.iter_mut().zip(sprite_window) {
            if inside {
                *mask = by_sprites;
            }
        }
    }
    for index in [1, 0] {
        if r.control >> (13 + index) & 1 == 0 || !is_between(line, r.window_y[index]) {
            continue;
        }
        let inside = r.window_in.to_le_bytes()[index];
        let range = r.window_x[index];
        let (start, end) = (usize::from(range >> 8), usize::from(range & 0xFF));
        if start <= end {
            masks[start.min(WIDTH)..end.min(WIDTH)].fill(inside);
        } else {
            masks[..end.min(WIDTH)].fill(inside);
            masks[start.min(WIDTH)..].fill(inside);
        }
    }
    Some(masks)
}

fn cut(row: &mut Row, masks: &[u8; WIDTH], bit: u32) {
    for (pixel, &mask) in row.iter_mut().zip(masks) {
        *pixel &= u16::from(mask >> bit & 1).wrapping_neg();
    }
}

/// Mixes two colours, each channel at most full.
fn blend(first: u32, second: u32, weights: [u32; 2]) -> u32 {
    let channel = |at: u32| {
        let [a, b] = [first, second].map(|color| color >> (at + 3) & 31);
        let mixed = ((a * weights[0] + b * weights[1]) >> 4).min(31);
        (mixed << 3 | mixed >> 2) << at
    };
    channel(0) | channel(8) | channel(16)
}

fn change_light(color: u32, light: u32, brighter: bool) -> u32 {
    let channel = |at: u32| {
        let old = color >> (at + 3) & 31;
        let new = if brighter {
            old + (((31 - old) * light) >> 4)
        } else {
            old - ((old * light) >> 4)
        };
        (new << 3 | new >> 2) << at
    };
    channel(0) | channel(8) | channel(16)
}

impl Console {
    pub(crate) fn draw_line(&mut self, line: usize) {
        debug_assert!(line < HEIGHT);
        let ppu = &mut self.ppu;
        let r = &ppu.registers;
        let out = &mut ppu.pixels[line * WIDTH..][..WIDTH];
        if r.control & FORCED_BLANK != 0 {
            out.fill(0xFF_FFFF);
            return;
        }
        let vram = &self.memory[VRAM..PALETTE];
        let mode = r.control & 7;
        let mut sprites = [0; WIDTH];
        let mut sprite_window = [false; WIDTH];
        let mut half_transparent = false;
        if r.control & SPRITES_ON != 0 {
            let oam = &self.memory[crate::memory::OAM..crate::memory::ROM];
            half_transparent =
                ppu.sprites
                    .draw(r, vram, oam, line, &mut sprites, &mut sprite_window);
        }
        let masks = window_masks(r, line, &sprite_window);
        let blend_mode = r.blend >> 6 & 3;
        let needs_second = blend_mode == 1 || half_transparent;
        let mut stack = Stack {
            top: [0; WIDTH],
            second: [0; WIDTH],
        };
        let mut direct = Direct::default();
        for index in 0..4 {
            if r.control >> (8 + index) & 1 == 0 {
                continue;
            }
            let mut row = [0; WIDTH];
            match (mode, index) {
                (0, _) | (1, 0 | 1) => draw_text(r, vram, index, line, &mut row),
                (1, 2) | (2, 2 | 3) => draw_affine(r, vram, index, line, &mut row),
                (3..=5, 2) => draw_bitmap(r, vram, line, &mut row, &mut direct),
                _ => continue,
            }
            if let Some(masks) = &masks {
                cut(&mut row, masks, index as u32);
            }
            stack.add(&row, needs_second);
        }
        if r.control & SPRITES_ON != 0 {
            if let Some(masks) = &masks {
                cut(&mut sprites, masks, 4);
            }
            stack.add(&sprites, needs_second);
        }
        let color = |pixel: u16, x: usize| {
            if direct.is_used && layer(pixel) == 4 {
                direct.colors[x]
            } else {
                ppu.colors[usize::from(pixel & 0x1FF)]
            }
        };
        if blend_mode == 0 && !half_transparent {
            if direct.is_used {
                for (x, (out, &pixel)) in out.iter_mut().zip(&stack.top).enumerate() {
                    *out = color(pixel, x);
                }
            } else {
                for (out, &pixel) in out.iter_mut().zip(&stack.top) {
                    *out = ppu.colors[usize::from(pixel & 0x1FF)];
                }
            }
            return;
        }
        let (first_targets, second_targets) = (r.blend & 0x3F, r.blend >> 8);
        let weights = [r.blend_weights & 31, r.blend_weights >> 8].map(|w| u32::from(w.min(16)));
        let light = u32::from(r.blend_light.min(16));
        for x in 0..WIDTH {
            let (top, second) = (stack.top[x], stack.second[x]);
            let mut result = color(top, x);
            let allowed = masks.as_ref().is_none_or(|masks| masks[x] & 0x20 != 0);
            let is_first = allowed && layer(top) & first_targets != 0;
            let see_through = top & HALF_TRANSPARENT != 0;
            if (see_through || is_first && blend_mode == 1) && layer(second) & second_targets != 0 {
                result = blend(result, color(second, x), weights);
            } else if is_first && blend_mode >= 2 {
                result = change_light(result, light, blend_mode == 2);
            }
            out[x] = result;
        }
    }
}
