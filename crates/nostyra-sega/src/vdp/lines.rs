//! Lines of the picture, and what of the last picture can stay.

use super::background::Background;
use super::pixels::*;
use super::sprites::{SpriteList, SpriteRow, MARGIN};
use super::*;
use crate::paint::paint;

/// When the leftmost pixel appears.
const PICTURE: i32 = DRAW - 160;

/// A line as it was last drawn, with everything it was made of.
#[derive(Clone)]
pub(super) struct Line {
    background: Option<Background>,
    /// KiB of VRAM that the background and the sprites came from.
    background_pages: u64,
    sprite_pages: u64,
    /// KiB that changed since.
    changed_pages: u64,
    sprites: SpriteList,
    palette: u32,
    shading: bool,
    /// Whether the first eight pixels show the backdrop.
    blank_left: bool,
    /// The background without sprites.
    numbers: [u8; WIDTH],
}

impl Default for Line {
    fn default() -> Self {
        Self {
            background: None,
            background_pages: 0,
            sprite_pages: 0,
            changed_pages: 0,
            sprites: SpriteList::default(),
            palette: 0,
            shading: false,
            blank_left: false,
            numbers: [0; WIDTH],
        }
    }
}

impl Vdp {
    pub(super) fn visible_line(&mut self, line: usize) {
        let sprites = if self.enabled() {
            let sprites = self.sprites_of_line(line);
            self.check_collision(&sprites);
            sprites
        } else {
            self.cut_off = false;
            SpriteList::default()
        };
        // After the end of its own picture, a frame that is not shown may have come to the next.
        if self.drawing || self.picture_end > 0 {
            self.draw_line(line, &sprites);
        }
    }

    /// The display was switched on or off, maybe in the middle of a line that is drawn
    /// already. This only corrects the picture.
    pub(super) fn display_switched(&mut self, now: i32) {
        let (line, time) = self.position(now);
        let line = usize::from(line);
        let pixel = if self.h40() { 8 } else { 10 };
        let across = usize::try_from((time - PICTURE) / pixel).unwrap_or(0);
        if !self.drawing || time < DRAW || line >= self.height() || across >= self.width() {
            return;
        }
        let start = line * WIDTH;
        let before: [u32; WIDTH] = std::array::from_fn(|x| self.pixels[start + x]);
        let (flags, cut_off) = (self.flags, self.cut_off);
        let sprites = if self.enabled() {
            self.sprites_of_line(line)
        } else {
            SpriteList::default()
        };
        self.draw_line(line, &sprites);
        (self.flags, self.cut_off) = (flags, cut_off);
        self.pixels[start..start + across].copy_from_slice(&before[..across]);
        // What is there now is no whole line.
        self.lines[line].background = None;
    }

    fn draw_line(&mut self, line: usize, sprites: &SpriteList) {
        if self.changed_pages != 0 {
            for line in self.lines.iter_mut() {
                line.changed_pages |= self.changed_pages;
            }
            self.changed_pages = 0;
        }
        let shading = self.shading();
        let blank_left = self.registers[0] & 0x20 != 0;
        let background = self.background_of_line(line);
        let old = &self.lines[line];
        let changed = old.changed_pages;
        let same_background =
            changed & old.background_pages == 0 && old.background.as_ref() == Some(&background);
        if same_background
            && changed & old.sprite_pages == 0
            && old.palette == self.palette_changes
            && old.shading == shading
            && old.blank_left == blank_left
            && old.sprites == *sprites
        {
            return;
        }
        if !same_background {
            let mut numbers = [0; WIDTH];
            let pages = self.draw_background(line, &background, &mut numbers);
            let line = &mut self.lines[line];
            line.numbers = numbers;
            line.background_pages = pages;
            line.background = Some(background);
        }
        let mut row: SpriteRow = [0; WIDTH + 2 * MARGIN];
        let sprite_pages = self.draw_sprites(sprites, &mut row);
        let mut numbers = self.lines[line].numbers;
        let covered = row[MARGIN..].as_chunks().0.iter();
        for (under, over) in numbers.as_chunks_mut().0.iter_mut().zip(covered) {
            let (below, sprite) = (u64::from_le_bytes(*under), u64::from_le_bytes(*over));
            let pixels = if shading {
                shade(below, sprite)
            } else if sprite == 0 {
                below & all(0x3F)
            } else {
                cover(sprite, below) & all(0x3F)
            };
            *under = pixels.to_le_bytes();
        }
        if blank_left {
            numbers[..8].fill(0);
        }
        let out = &mut self.pixels[line * WIDTH..][..WIDTH];
        paint(&numbers, &self.palette, out);
        let line = &mut self.lines[line];
        line.changed_pages = 0;
        line.sprite_pages = sprite_pages;
        line.sprites = *sprites;
        line.palette = self.palette_changes;
        line.shading = shading;
        line.blank_left = blank_left;
    }

    pub(super) fn set_color(&mut self, number: usize) {
        if number != 0 {
            self.show_color(number, number);
        }
        if number == usize::from(self.registers[7] & 0x3F) {
            self.update_backdrop();
        }
        self.palette_changes = self.palette_changes.wrapping_add(1);
    }

    /// Transparent pixels have number 0, whose own colour never shows.
    pub(super) fn update_backdrop(&mut self) {
        self.show_color(0, usize::from(self.registers[7] & 0x3F));
        self.palette_changes = self.palette_changes.wrapping_add(1);
    }

    /// Fills in all shades of a pixel's colour number.
    fn show_color(&mut self, pixel: usize, number: usize) {
        let value = self.cram[number];
        let levels = [value >> 1, value >> 5, value >> 9].map(|c| u32::from(c & 7));
        let color = |level: fn(u32) -> u32| {
            let [r, g, b] = levels.map(level);
            r << 16 | g << 8 | b
        };
        self.palette[pixel] = color(|c| c * 2 * 255 / 14);
        self.palette[pixel | SHADOW] = color(|c| c * 255 / 14);
        self.palette[pixel | LIGHT] = color(|c| (c + 7) * 255 / 14);
    }

    pub(super) fn refresh_palette(&mut self) {
        for number in 1..64 {
            self.set_color(number);
        }
        self.update_backdrop();
    }
}

/// Places of the darker and brighter colours in the palette.
const SHADOW: usize = 0x40;
const LIGHT: usize = 0x80;

/// Eight pixels with shadows and highlights. What is not raised lies in the shadow; two
/// colours of the last sprite palette change the brightness instead of covering.
#[inline]
fn shade(below: u64, sprites: u64) -> u64 {
    let number = below & all(0x3F);
    let raised = with_bit::<7>(below);
    let shadow = !raised & all(SHADOW as u8);
    if sprites == 0 {
        return number | shadow;
    }
    let front = with_bit::<6>(sprites);
    let covers = opaque(sprites) & (front | !with_bit::<6>(below));
    let color = sprites & all(0x3F);
    let brighter = equal(color, 0x3E);
    let darker = equal(color, 0x3F);
    // The last colour but one of each palette is never in the shadow.
    let bright = front | equal(color & all(0xF), 0xE);
    let sprite = color | shadow & !bright;
    let lit = number | raised & all(LIGHT as u8);
    let dark = number | all(SHADOW as u8);
    let covered = select(brighter, lit, select(darker, dark, sprite));
    select(covers, covered, number | shadow)
}

/// 0xFF where a pixel has this value. Bit 7 must not be set in either.
#[inline]
fn equal(pixels: u64, value: u8) -> u64 {
    let different = (pixels ^ all(value)) + all(0x7F);
    !with_bit::<7>(different)
}

#[inline]
fn select(mask: u64, yes: u64, no: u64) -> u64 {
    yes & mask | no & !mask
}
