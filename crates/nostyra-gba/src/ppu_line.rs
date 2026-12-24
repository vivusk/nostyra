//! Puts a line together.
//!
//! A pixel of a layer is one 16-bit number: its colour's index (bits 0 to 8, sprites from 256
//! on), two marks for the colour effects, and its rank, which grows with the priority. A
//! transparent pixel is 0. Laying one layer over another is then one maximum per pixel.

use crate::console::{Console, HEIGHT, WIDTH};
use crate::memory::{OAM, PALETTE, ROM, VRAM};
use crate::ppu::{Affine, Registers, FORCED_BLANK, SPRITES_ON};
use crate::ppu_backgrounds::{draw_affine, draw_bitmap, draw_text};
use crate::ppu_sprites::Target;

pub type Row = [u16; WIDTH];

/// The pixel's layer is changed by the colour effects (a "first target").
const CHANGES: u16 = 0x200;
/// The pixel's layer can shine through (a "second target").
const SHINES: u16 = 0x400;
pub const RANK: u16 = 0xF800;
const RANK_BITS: u32 = 11;
/// Sprites' colours. Until `finish_sprites` this bit means "half transparent".
const SPRITE: u16 = 0x100;

/// Memory that a line was made from, one bit each: blocks of video memory of 2 KiB, then
/// from [`BANKS`] on the palette in banks of 16 colours.
pub type Uses = u128;
pub const BLOCK_BITS: u32 = 11;
pub const BANKS: u32 = 48;

/// Everything but memory that decides how a line looks. What does not matter is zero.
#[derive(Clone, Copy, Default, PartialEq)]
struct Key {
    control: u16,
    backgrounds: [u16; 4],
    scroll: [[u16; 2]; 4],
    affine: [Affine; 2],
    /// Of the windows that the line lies in.
    window_x: [Option<u16>; 2],
    window_in: u16,
    window_out: u16,
    mosaic: u16,
    blend: u16,
    blend_weights: u16,
    blend_light: u16,
    /// Stands for all sprites on the line.
    sprites: u64,
}

/// What a line in the picture was made from.
#[derive(Clone, Copy, Default)]
pub struct Drawn {
    key: Key,
    uses: Uses,
    /// The number of changes to video memory by then, plus one; 0 if never drawn.
    at: u64,
}

/// When which part of video memory changed last, counted in changes.
pub struct Changes {
    count: u64,
    last: [u64; 80],
}

impl Changes {
    pub fn new() -> Self {
        Self {
            count: 1,
            last: [1; 80],
        }
    }

    /// Bits as in [`Uses`].
    #[inline]
    pub fn mark(&mut self, first: usize, last: usize) {
        self.count += 1;
        for part in &mut self.last[first..=last] {
            *part = self.count;
        }
    }

    fn any_since(&self, mut parts: Uses, then: u64) -> bool {
        if self.count <= then {
            return false;
        }
        while parts != 0 {
            if self.last[parts.trailing_zeros() as usize] > then {
                return true;
            }
            parts &= parts - 1;
        }
        false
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

/// Backgrounds that exist in a mode, one bit each: tiles, and rotated ones.
fn backgrounds_of(mode: u16) -> [u16; 2] {
    match mode {
        0 => [0b1111, 0],
        1 => [0b0011, 0b0100],
        2 => [0, 0b1100],
        3..=5 => [0, 0b0100],
        _ => [0, 0],
    }
}

#[inline(never)]
fn key(r: &Registers, line: usize, sprites: u64) -> Key {
    let mut key = Key {
        control: r.control,
        ..Key::default()
    };
    if r.control & FORCED_BLANK != 0 {
        return key;
    }
    let [tiled, rotated] = backgrounds_of(r.control & 7);
    let shown = r.control >> 8 & (tiled | rotated);
    let mut has_mosaic = r.control & SPRITES_ON != 0;
    for index in 0..4 {
        if shown >> index & 1 == 0 {
            continue;
        }
        key.backgrounds[index] = r.backgrounds[index];
        has_mosaic |= r.backgrounds[index] >> 6 & 1 != 0;
        if tiled >> index & 1 != 0 {
            key.scroll[index] = r.scroll[index];
        } else {
            key.affine[index - 2] = r.affine[index - 2];
        }
    }
    if has_mosaic {
        key.mosaic = r.mosaic;
    }
    if r.control >> 13 != 0 {
        for index in 0..2 {
            if r.control >> (13 + index) & 1 != 0 && is_between(line, r.window_y[index]) {
                key.window_x[index] = Some(r.window_x[index]);
            }
        }
        (key.window_in, key.window_out) = (r.window_in, r.window_out);
    }
    key.blend = r.blend;
    key.blend_weights = r.blend_weights;
    key.blend_light = r.blend_light;
    key.sprites = sprites;
    key
}

/// What the windows let through at each pixel: bits as in WININ. `None` if no window is on.
#[inline(never)]
fn window_masks(key: &Key, sprite_window: &[bool; WIDTH]) -> Option<[u8; WIDTH]> {
    if key.control >> 13 == 0 {
        return None;
    }
    let [outside, by_sprites] = key.window_out.to_le_bytes();
    let mut masks = [outside; WIDTH];
    if key.control >> 15 != 0 {
        for (mask, &inside) in masks.iter_mut().zip(sprite_window) {
            if inside {
                *mask = by_sprites;
            }
        }
    }
    for index in [1, 0] {
        let Some(range) = key.window_x[index] else {
            continue;
        };
        let inside = key.window_in.to_le_bytes()[index];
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

/// All ones if the bit is set.
#[inline(always)]
fn all_if(mask: u8, bit: u32) -> u16 {
    u16::from(mask >> bit & 1).wrapping_neg()
}

/// Bit 5 of a window's mask allows colour effects.
#[inline(always)]
fn effects(mask: u8) -> u16 {
    !CHANGES | u16::from(mask >> 5 & 1) << CHANGES.trailing_zeros()
}

#[inline(never)]
fn cut(row: &mut Row, masks: &[u8; WIDTH], bit: u32) {
    for (pixel, &mask) in row.iter_mut().zip(masks) {
        *pixel &= all_if(mask, bit) & effects(mask);
    }
}

/// Gives the pixels of sprites their final form: as `marks` says, and half transparent ones
/// always blend.
#[inline(never)]
fn finish_sprites(row: &mut Row, masks: Option<&[u8; WIDTH]>, marks: u16, blends_half: bool) {
    let half = u16::from(blends_half);
    let finish = |pixel: u16, visible: u16, marks: u16| {
        let opaque = u16::from(pixel != 0).wrapping_neg() & visible;
        (pixel | SPRITE | marks | (pixel & SPRITE) << 1 & half.wrapping_neg()) & opaque
    };
    if let Some(masks) = masks {
        for (pixel, &mask) in row.iter_mut().zip(masks) {
            *pixel = finish(*pixel, all_if(mask, 4), marks & effects(mask));
        }
    } else {
        for pixel in row {
            *pixel = finish(*pixel, !0, marks);
        }
    }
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

// Colours to calculate with: ten bits per channel, five of them used, so that one
// multiplication does all three at once.

const FIVE_BITS: u32 = 0x01F0_7C1F;

/// From the 15 bits of the palette.
#[inline(always)]
pub fn spread(color: u16) -> u32 {
    let color = u32::from(color);
    (color & 31) << 20 | (color & 0x3E0) << 5 | color >> 10 & 31
}

/// To eight bits per channel.
#[inline(always)]
pub fn to_xrgb(spread: u32) -> u32 {
    let five = spread >> 4 & 0x1F_0000 | spread >> 2 & 0x1F00 | spread & 31;
    five << 3 | five >> 2 & 0x07_0707
}

/// Mixes two colours, each channel at most full.
#[inline(always)]
fn blend(first: u32, second: u32, weights: [u32; 2]) -> u32 {
    let sum = (first * weights[0] + second * weights[1]) >> 4;
    let too_much = sum & 0x0200_8020;
    (sum | too_much - (too_much >> 5)) & FIVE_BITS
}

#[inline(always)]
fn change_light(color: u32, light: u32, brighter: bool) -> u32 {
    if brighter {
        color + ((FIVE_BITS - color) * light >> 4 & FIVE_BITS)
    } else {
        color - (color * light >> 4 & FIVE_BITS)
    }
}

/// `new` where the mask is set.
#[inline(always)]
fn choose(old: u32, new: u32, condition: u16) -> u32 {
    let mask = u32::from(condition).wrapping_neg();
    old & !mask | new & mask
}

/// The colours of a row, `direct` for those of the background with this rank.
#[inline(never)]
fn look_up(row: &Row, colors: &[u32; 512], direct: Option<(&[u32; WIDTH], u16)>) -> [u32; WIDTH] {
    let mut result = [0; WIDTH];
    for (result, &pixel) in result.iter_mut().zip(row) {
        *result = colors[usize::from(pixel & 0x1FF)];
    }
    if let Some((direct, rank)) = direct {
        for ((result, &pixel), &direct) in result.iter_mut().zip(row).zip(direct) {
            *result = choose(*result, direct, u16::from(pixel & RANK == rank));
        }
    }
    result
}

impl Console {
    #[inline(never)]
    pub(crate) fn draw_line(&mut self, line: usize) {
        debug_assert!(line < HEIGHT);
        let ppu = &mut self.ppu;
        let r = &ppu.registers;
        let oam = &self.memory[OAM..ROM];
        let sprites_on = r.control & SPRITES_ON != 0;
        let sprites = if sprites_on {
            ppu.sprites.fingerprint(oam, line)
        } else {
            0
        };
        let key = key(r, line, sprites);
        let drawn = &mut ppu.lines[line];
        let unchanged =
            drawn.at != 0 && drawn.key == key && !ppu.changes.any_since(drawn.uses, drawn.at - 1);
        if unchanged {
            return;
        }
        (drawn.key, drawn.at) = (key, ppu.changes.count + 1);
        let out: &mut [u32; WIDTH] = match ppu.pixels[line * WIDTH..].first_chunk_mut() {
            Some(out) => out,
            None => return,
        };
        if r.control & FORCED_BLANK != 0 {
            drawn.uses = 0;
            out.fill(0xFF_FFFF);
            return;
        }
        // The backdrop is always there.
        drawn.uses = 1 << BANKS;
        let uses = &mut drawn.uses;
        let vram = &self.memory[VRAM..PALETTE];
        let blend_mode = r.blend >> 6 & 3;
        // `layer` as in the blend and window registers.
        let marks = |layer: usize| {
            let changes = blend_mode != 0 && r.blend >> layer & 1 != 0;
            u16::from(changes) * CHANGES | (r.blend >> (8 + layer) & 1) * SHINES
        };
        let mut sprites = [0; WIDTH];
        let mut sprite_window = [false; WIDTH];
        let target = Target {
            row: &mut sprites,
            window: &mut sprite_window,
            uses,
        };
        let half_transparent = sprites_on && ppu.sprites.draw(r, vram, oam, line, target);
        let masks = window_masks(&key, &sprite_window);
        let needs_second = blend_mode == 1 || half_transparent;
        let mut stack = Stack {
            top: [marks(5); WIDTH],
            second: [0; WIDTH],
        };
        if let Some(masks) = &masks {
            for (pixel, &mask) in stack.top.iter_mut().zip(masks) {
                *pixel &= effects(mask);
            }
        }
        let mut direct = None;
        let [tiled, rotated] = backgrounds_of(r.control & 7);
        for index in 0..4 {
            if r.control >> (8 + index) & (tiled | rotated) >> index & 1 == 0 {
                continue;
            }
            let priority = r.backgrounds[index] & 3;
            let rank = (1 + (3 - priority) * 5 + (3 - index as u16)) << RANK_BITS;
            let attributes = rank | marks(index);
            let mut row = [0; WIDTH];
            if tiled >> index & 1 != 0 {
                draw_text(r, vram, index, line, attributes, &mut row, uses);
            } else if r.control & 7 < 3 {
                draw_affine(r, vram, index, line, attributes, &mut row, uses);
            } else {
                direct = draw_bitmap(r, vram, line, attributes, &mut row, uses)
                    .map(|colors| (colors, rank));
            }
            if let Some(masks) = &masks {
                cut(&mut row, masks, index as u32);
            }
            stack.add(&row, needs_second);
        }
        // With changing light, half transparent sprites need to be told from others.
        let is_mixed = half_transparent && blend_mode >= 2;
        let half: Option<Row> = is_mixed.then_some(sprites);
        if sprites_on {
            finish_sprites(&mut sprites, masks.as_ref(), marks(4), !is_mixed);
            stack.add(&sprites, needs_second);
        }
        let direct = direct.as_ref().map(|(colors, rank)| (colors, *rank));
        let top = look_up(&stack.top, &ppu.spread, direct);
        let weights = [r.blend_weights & 31, r.blend_weights >> 8].map(|w| u32::from(w.min(16)));
        let light = u32::from(r.blend_light.min(16));
        let brighter = blend_mode == 2;
        if !needs_second && (blend_mode == 0 || light == 0) {
            for (out, &color) in out.iter_mut().zip(&top) {
                *out = to_xrgb(color);
            }
        } else if !needs_second {
            for ((out, &color), &pixel) in out.iter_mut().zip(&top).zip(&stack.top) {
                let lit = change_light(color, light, brighter);
                *out = to_xrgb(choose(color, lit, u16::from(pixel & CHANGES != 0)));
            }
        } else {
            let second = look_up(&stack.second, &ppu.spread, direct);
            for x in 0..WIDTH {
                let (color, pixel) = (top[x], stack.top[x]);
                let shines = stack.second[x] & SHINES != 0;
                let mixed = blend(color, second[x], weights);
                out[x] = to_xrgb(match &half {
                    None => choose(color, mixed, u16::from(pixel & CHANGES != 0 && shines)),
                    Some(half) => {
                        let see_through = pixel & SPRITE != 0 && half[x] & SPRITE != 0;
                        if see_through && shines {
                            mixed
                        } else if pixel & CHANGES != 0 {
                            change_light(color, light, brighter)
                        } else {
                            color
                        }
                    }
                });
            }
        }
    }
}

/// The rank of sprites, as it lies in a pixel, with their mark for shining through.
pub fn sprite_attributes(r: &Registers, priority: u16, half_transparent: bool) -> u16 {
    (1 + (3 - priority) * 5 + 4) << RANK_BITS
        | (r.blend >> 12 & 1) * SHINES
        | u16::from(half_transparent) * SPRITE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_calculated_channel_by_channel() {
        let channels = |c: u32| [c >> 20 & 31, c >> 10 & 31, c & 31];
        let mut seed = 1u32;
        for _ in 0..20_000 {
            seed = seed.wrapping_mul(0x41C6_4E6D).wrapping_add(12345);
            let (a, b) = (
                spread((seed >> 1) as u16 & 0x7FFF),
                spread((seed >> 16) as u16),
            );
            let (w, v) = (seed >> 3 & 31, seed >> 9 & 31);
            let [w, v] = [w, v].map(|w| w.min(16));
            let mixed = channels(blend(a, b, [w, v]));
            let [lighter, darker] = [true, false].map(|up| channels(change_light(a, w, up)));
            for (i, (a, b)) in channels(a).into_iter().zip(channels(b)).enumerate() {
                assert_eq!(mixed[i], ((a * w + b * v) >> 4).min(31));
                assert_eq!(lighter[i], a + ((31 - a) * w >> 4));
                assert_eq!(darker[i], a - (a * w >> 4));
            }
        }
        assert_eq!(to_xrgb(spread(0x7FFF)), 0xFF_FFFF);
        assert_eq!(to_xrgb(spread(0x001F)), 0xFF_0000);
        assert_eq!(to_xrgb(spread(0x0010)), 0x84_0000);
    }
}
