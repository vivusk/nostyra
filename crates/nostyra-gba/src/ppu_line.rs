//! Puts a line together.
//!
//! A pixel of a layer is one 16-bit number: its colour's index (bits 0 to 8, sprites from 256
//! on), two marks for the colour effects, and its rank, which grows with the priority. A
//! transparent pixel is 0. Laying one layer over another is then one maximum per pixel.

use std::array;

use crate::console::{Console, HEIGHT, WIDTH};
use crate::memory::{OAM, PALETTE, ROM, VRAM};
use crate::ppu::{Affine, Registers, FORCED_BLANK, SPRITES_ON};
use crate::ppu_backgrounds::{draw_affine, draw_bitmap, draw_text};
use crate::ppu_sprites::{Sprites, Target};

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
    /// Stands for all sprites on the line.
    sprites: u64,
}

/// How the colours of a line come from its layers.
#[derive(Clone, Copy, PartialEq)]
enum Finish {
    /// They are not just made from the two uppermost layers: only drawing it all again
    /// helps.
    Once,
    /// As in the palette.
    Plain,
    /// Brighter or darker.
    Light,
    /// Two layers mixed.
    Mix,
}

/// A line in the picture, and what it was made from.
#[derive(Clone, Copy)]
pub struct Drawn {
    key: Key,
    uses: Uses,
    /// The number of changes to video memory by then, plus one; 0 if never drawn.
    at: u64,
    finish: Finish,
    /// Registers for blending and light.
    strength: [u16; 2],
    stack: Stack,
}

impl Drawn {
    pub fn new() -> Self {
        Self {
            key: Key::default(),
            uses: 0,
            at: 0,
            finish: Finish::Once,
            strength: [0; 2],
            stack: Stack {
                top: [0; WIDTH],
                second: [0; WIDTH],
            },
        }
    }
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
#[derive(Clone, Copy)]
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
    (sum | (too_much - (too_much >> 5))) & FIVE_BITS
}

#[inline(always)]
fn change_light(color: u32, light: u32, brighter: bool) -> u32 {
    if brighter {
        color + (((FIVE_BITS - color) * light) >> 4 & FIVE_BITS)
    } else {
        color - ((color * light) >> 4 & FIVE_BITS)
    }
}

/// `new` where the mask is set.
#[inline(always)]
fn choose(old: u32, new: u32, condition: u16) -> u32 {
    let mask = u32::from(condition).wrapping_neg();
    old & !mask | new & mask
}

/// The colours of a group of pixels.
#[inline(always)]
fn look_up(pixels: &[u16; GROUP], colors: &[u32; 512]) -> [u32; GROUP] {
    pixels.map(|pixel| colors[usize::from(pixel & 0x1FF)])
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
        let strength = [r.blend_weights, r.blend_light];
        let mut same_rows = false;
        if drawn.at != 0 && drawn.key == key {
            let changed = |parts| ppu.changes.any_since(drawn.uses & parts, drawn.at - 1);
            same_rows = !changed((1 << BANKS) - 1);
            let same_strength = match drawn.finish {
                Finish::Plain => true,
                Finish::Light => drawn.strength[1] == strength[1],
                Finish::Mix => drawn.strength[0] == strength[0],
                Finish::Once => drawn.strength == strength,
            };
            if same_rows && same_strength && !changed(!0 << BANKS) {
                return;
            }
        }
        (drawn.key, drawn.strength, drawn.at) = (key, strength, ppu.changes.count + 1);
        let Some(out) = ppu.pixels[line * WIDTH..].first_chunk_mut() else {
            return;
        };
        if r.control & FORCED_BLANK != 0 {
            (drawn.uses, drawn.finish) = (0, Finish::Once);
            out.fill(0xFF_FFFF);
            return;
        }
        if !same_rows || drawn.finish == Finish::Once {
            let vram = &self.memory[VRAM..PALETTE];
            let parts = Parts {
                sprites: &ppu.sprites,
                changes: &ppu.changes,
                rows: &mut ppu.rows[line],
            };
            let special = stack_layers(r, parts, vram, oam, line, drawn);
            if let Some(special) = special {
                finish_special(drawn, &special, &ppu.colors.spread, out);
                return;
            }
        }
        finish(drawn, &ppu.colors, out);
    }
}

/// What a line needs beside its two uppermost layers.
struct Special {
    /// The colours of a bitmap, and the rank of its pixels.
    direct: Option<([u32; WIDTH], u16)>,
    /// The sprites, if half transparent ones have to be told from others.
    half: Option<Row>,
}

/// Everything but memory that decides how a background's part of a line looks.
#[derive(Clone, Copy, PartialEq)]
struct BackgroundKey {
    /// Zero if there is nothing yet: a background always has a rank.
    attributes: u16,
    is_tiled: bool,
    control: u16,
    scroll: [u16; 2],
    affine: Affine,
    mosaic: u16,
}

impl BackgroundKey {
    const EMPTY: Self = Self {
        attributes: 0,
        is_tiled: false,
        control: 0,
        scroll: [0; 2],
        affine: Affine::EMPTY,
        mosaic: 0,
    };
}

/// A background's part of a line, kept because often only something else changes.
#[derive(Clone, Copy)]
pub struct KeptRow {
    key: BackgroundKey,
    uses: Uses,
    /// The number of changes to video memory by then.
    at: u64,
    row: Row,
}

impl KeptRow {
    pub const EMPTY: Self = Self {
        key: BackgroundKey::EMPTY,
        uses: 0,
        at: 0,
        row: [0; WIDTH],
    };

    /// Draws the row again if it is not up to date.
    #[inline(always)]
    fn update(
        &mut self,
        r: &Registers,
        vram: &[u8],
        changes: &Changes,
        [index, line]: [usize; 2],
        [attributes, tiled]: [u16; 2],
    ) {
        let control = r.backgrounds[index];
        let is_tiled = tiled >> index & 1 != 0;
        let mut key = BackgroundKey {
            attributes,
            is_tiled,
            control,
            ..BackgroundKey::EMPTY
        };
        if is_tiled {
            key.scroll = r.scroll[index];
        } else {
            key.affine = r.affine[index - 2];
        }
        if control >> 6 & 1 != 0 {
            key.mosaic = r.mosaic;
        }
        let memory = self.uses & ((1 << BANKS) - 1);
        if self.key == key && !changes.any_since(memory, self.at) {
            return;
        }
        (self.key, self.at, self.uses) = (key, changes.count, 0);
        let (row, uses) = (&mut self.row, &mut self.uses);
        if is_tiled {
            draw_text(r, vram, index, line, attributes, row, uses);
        } else {
            row.fill(0);
            draw_affine(r, vram, index, line, attributes, row, uses);
        }
    }
}

/// The parts of a line that are kept beside its layers.
struct Parts<'a> {
    sprites: &'a Sprites,
    changes: &'a Changes,
    rows: &'a mut [KeptRow; 4],
}

/// Draws all layers of a line and lays them over each other.
#[inline(never)]
fn stack_layers(
    r: &Registers,
    parts: Parts<'_>,
    vram: &[u8],
    oam: &[u8],
    line: usize,
    drawn: &mut Drawn,
) -> Option<Special> {
    let Drawn {
        key, uses, stack, ..
    } = drawn;
    // The backdrop is always there.
    *uses = 1 << BANKS;
    let blend_mode = r.blend >> 6 & 3;
    // `layer` as in the blend and window registers.
    let marks = |layer: usize| {
        let changes = blend_mode != 0 && r.blend >> layer & 1 != 0;
        (u16::from(changes) * CHANGES) | ((r.blend >> (8 + layer) & 1) * SHINES)
    };
    let mut sprite_row = [0; WIDTH];
    let mut sprite_window = [false; WIDTH];
    let target = Target {
        row: &mut sprite_row,
        window: &mut sprite_window,
        uses,
    };
    let sprites_on = r.control & SPRITES_ON != 0;
    let half_transparent = sprites_on && parts.sprites.draw(r, vram, oam, line, target);
    let masks = window_masks(key, &sprite_window);
    let needs_second = blend_mode == 1 || half_transparent;
    *stack = Stack {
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
        let mut bitmap_row;
        let row = if r.control & 7 < 3 {
            let kept = &mut parts.rows[index];
            let place = [index, line];
            kept.update(r, vram, parts.changes, place, [attributes, tiled]);
            *uses |= kept.uses;
            &kept.row
        } else {
            bitmap_row = [0; WIDTH];
            let colors = draw_bitmap(r, vram, line, attributes, &mut bitmap_row, uses);
            direct = colors.map(|colors| (colors, rank));
            &bitmap_row
        };
        if let Some(masks) = &masks {
            let mut row = *row;
            cut(&mut row, masks, index as u32);
            stack.add(&row, needs_second);
        } else {
            stack.add(row, needs_second);
        }
    }
    // With changing light, half transparent sprites need to be told from others.
    let is_mixed = half_transparent && blend_mode >= 2;
    let half = is_mixed.then_some(sprite_row);
    if sprites_on {
        finish_sprites(&mut sprite_row, masks.as_ref(), marks(4), !is_mixed);
        stack.add(&sprite_row, needs_second);
    }
    let is_special = is_mixed || direct.is_some();
    drawn.finish = match blend_mode {
        _ if is_special => Finish::Once,
        _ if needs_second => Finish::Mix,
        0 => Finish::Plain,
        _ => Finish::Light,
    };
    is_special.then_some(Special { direct, half })
}

fn weights(strength: [u16; 2]) -> [u32; 2] {
    [strength[0] & 31, strength[0] >> 8].map(|weight| u32::from(weight.min(16)))
}

/// The palette twice: to calculate with (see [`spread`]), and as it goes into the picture.
pub struct Colors {
    spread: [u32; 512],
    plain: [u32; 512],
}

impl Colors {
    pub const fn new() -> Self {
        Self {
            spread: [0; 512],
            plain: [0; 512],
        }
    }

    pub fn set(&mut self, index: usize, color: u16) {
        self.spread[index] = spread(color);
        self.plain[index] = to_xrgb(spread(color));
    }
}

/// Pixels that are finished together.
const GROUP: usize = 16;

/// From layers to colours.
#[inline(never)]
fn finish(drawn: &Drawn, colors: &Colors, out: &mut [u32; WIDTH]) {
    let [top, second] =
        [&drawn.stack.top, &drawn.stack.second].map(|row| row.as_chunks::<GROUP>().0);
    let light = u32::from(drawn.strength[1].min(16));
    let brighter = drawn.key.blend >> 6 & 3 == 2;
    let weights = weights(drawn.strength);
    let out = out.as_chunks_mut::<GROUP>().0;
    for ((out, top), second) in out.iter_mut().zip(top).zip(second) {
        // Which pixels are more than a colour of the palette: often none.
        let mut effects = [0; GROUP];
        match drawn.finish {
            Finish::Mix => {
                for ((effect, top), second) in effects.iter_mut().zip(top).zip(second) {
                    *effect = top >> 9 & second >> 10 & 1;
                }
            }
            Finish::Light if light != 0 => {
                for (effect, top) in effects.iter_mut().zip(top) {
                    *effect = top >> 9 & 1;
                }
            }
            _ => {}
        }
        if effects.iter().fold(0, |any, effect| any | effect) == 0 {
            for (out, &pixel) in out.iter_mut().zip(top) {
                *out = colors.plain[usize::from(pixel & 0x1FF)];
            }
            continue;
        }
        let own = look_up(top, &colors.spread);
        let changed = if drawn.finish == Finish::Mix {
            let below = look_up(second, &colors.spread);
            array::from_fn(|x| blend(own[x], below[x], weights))
        } else {
            own.map(|color| change_light(color, light, brighter))
        };
        for x in 0..GROUP {
            out[x] = to_xrgb(choose(own[x], changed[x], effects[x]));
        }
    }
}

/// The same for the rare lines that need more, pixel by pixel.
fn finish_special(drawn: &Drawn, special: &Special, colors: &[u32; 512], out: &mut [u32; WIDTH]) {
    let stack = &drawn.stack;
    let color = |pixel: u16, x: usize| match &special.direct {
        Some((direct, rank)) if pixel & RANK == *rank => direct[x],
        _ => colors[usize::from(pixel & 0x1FF)],
    };
    let blend_mode = drawn.key.blend >> 6 & 3;
    let weights = weights(drawn.strength);
    let light = u32::from(drawn.strength[1].min(16));
    for (x, out) in out.iter_mut().enumerate() {
        let (pixel, second) = (stack.top[x], stack.second[x]);
        let see_through = match &special.half {
            Some(half) => pixel & SPRITE != 0 && half[x] & SPRITE != 0,
            // The mark is only there if it is to be mixed.
            None => pixel & CHANGES != 0 && blend_mode < 2,
        };
        let own = color(pixel, x);
        *out = to_xrgb(if see_through && second & SHINES != 0 {
            blend(own, color(second, x), weights)
        } else if pixel & CHANGES != 0 && blend_mode >= 2 {
            change_light(own, light, blend_mode == 2)
        } else {
            own
        });
    }
}

/// The rank of sprites, as it lies in a pixel, with their mark for shining through.
pub fn sprite_attributes(r: &Registers, priority: u16, half_transparent: bool) -> u16 {
    ((1 + (3 - priority) * 5 + 4) << RANK_BITS)
        | ((r.blend >> 12 & 1) * SHINES)
        | (u16::from(half_transparent) * SPRITE)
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
                assert_eq!(lighter[i], a + (((31 - a) * w) >> 4));
                assert_eq!(darker[i], a - ((a * w) >> 4));
            }
        }
        assert_eq!(to_xrgb(spread(0x7FFF)), 0xFF_FFFF);
        assert_eq!(to_xrgb(spread(0x001F)), 0xFF_0000);
        assert_eq!(to_xrgb(spread(0x0010)), 0x84_0000);
    }
}
