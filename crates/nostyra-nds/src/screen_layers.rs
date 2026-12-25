//! Puts the layers of a 2D unit on top of each other: windows, blending and brightness.
//!
//! Every pixel keeps the two topmost layers. Colours have 6 bits from bits 0, 8 and 16 on,
//! so that a multiplication by up to 32 works on all three at once.

use crate::screen::{Screen, View};
use crate::screen_backgrounds::{self, Pixels, ROOM};
use crate::screen_sprites::{Sprites, BLENDS};
use crate::video::WIDTH;

/// The layer of a pixel, one bit each, in the order of the registers.
const LAYER: u32 = 24;
const SPRITES: u32 = 1 << (LAYER + 4);
const BACKDROP: u32 = 1 << (LAYER + 5);
/// It blends in its own way: the 3D picture by its alpha, a sprite by its note. Above a second
/// target brightness does not change it, even if it is opaque.
const OWN: u32 = 1 << 30;
/// In the window's line, next to the visible layers: effects are allowed.
const EFFECTS: u32 = 1 << 31;

const COLOR: u32 = 0x3F_3F3F;

pub struct Layers {
    /// The finished line.
    pub top: [u32; WIDTH],
    below: [u32; WIDTH],
    /// What may be seen where.
    window: [u32; WIDTH],
    sprites: Sprites,
    pixels: Pixels,
    solid_alpha: [u8; WIDTH],
    /// Whether some pixel is marked with [`OWN`].
    has_own: bool,
    keeps_below: bool,
    /// Background 0 is the 3D picture.
    pub has_solid: bool,
}

/// 15 bits to 18.
#[inline(always)]
pub const fn widen(color: u16) -> u32 {
    let color = color as u32;
    (color & 0x1F) << 1 | (color & 0x3E0) << 4 | (color & 0x7C00) << 7
}

/// 18 bits to 15.
#[inline(always)]
pub const fn narrow(color: u32) -> u16 {
    (color >> 1 & 0x1F | color >> 4 & 0x3E0 | color >> 7 & 0x7C00) as u16
}

/// Adds shares of two colours; `shift` says of how many parts.
#[inline(always)]
fn mix(front: u32, back: u32, [share, rest]: [u32; 2], shift: u32) -> u32 {
    let part = |mask: u32| ((front & mask) * share + (back & mask) * rest) >> shift;
    let sum = part(0x3F_003F) & 0x7F_007F | part(0x3F00) & 0x7F00;
    let over = sum & 0x40_4040;
    (sum | (over - (over >> 6))) & COLOR
}

/// The 3D picture above another layer, rounded to the nearest.
#[inline(always)]
fn blend_solid(front: u32, back: u32, alpha: u32) -> u32 {
    let half = 0x10_0010;
    let part = |mask: u32, half: u32| {
        ((front & mask) * (alpha + 1) + (back & mask) * (31 - alpha) + half) >> 5 & mask
    };
    part(0x3F_003F, half) | part(0x3F00, half << 8 & 0xFFFF)
}

#[inline(always)]
pub fn lighten(color: u32, share: u32) -> u32 {
    color + scale(COLOR - color, share)
}

#[inline(always)]
pub fn darken(color: u32, share: u32) -> u32 {
    color - scale(color, share)
}

#[inline(always)]
fn scale(color: u32, share: u32) -> u32 {
    (((color & 0x3F_003F) * share) >> 4) & 0x3F_003F | (((color & 0x3F00) * share) >> 4) & 0x3F00
}

impl Layers {
    pub fn new() -> Self {
        Self {
            top: [0; WIDTH],
            below: [0; WIDTH],
            window: [0; WIDTH],
            sprites: Sprites::new(),
            pixels: [0; ROOM],
            solid_alpha: [0; WIDTH],
            has_own: false,
            keeps_below: false,
            has_solid: false,
        }
    }

    pub fn begin(&mut self, screen: &Screen, view: &View<'_>, line: usize) {
        let control = screen.control();
        let backdrop = widen(view.memory.half(view.palette(false))) | BACKDROP;
        self.top.fill(backdrop);
        self.has_own = false;
        if control >> 12 & 1 != 0 {
            self.sprites.draw(screen, view, line);
        } else {
            self.sprites.clear();
        }
        self.has_solid = view.unit == 0 && (control >> 3 & 1 != 0 || control & 7 == 6);
        self.keeps_below = screen.blend() >> 6 & 3 == 1 || self.sprites.blends || self.has_solid;
        if self.keeps_below {
            self.below.fill(0);
        }
        self.arrange_windows(screen, line as u32);
    }

    fn arrange_windows(&mut self, screen: &Screen, line: u32) {
        let control = screen.control();
        // Six bits: five layers and the effects. The backdrop is visible everywhere.
        let bits = |layers: u32| (layers & 31) << LAYER | (layers >> 5) << 31 | BACKDROP;
        if control >> 13 & 7 == 0 {
            self.window.fill(bits(0x3F));
            return;
        }
        let [first, second, outside, sprites] = screen.window_layers().map(bits);
        self.window.fill(outside);
        if control >> 15 & 1 != 0 && control >> 12 & 1 != 0 {
            for (pixel, &inside) in self.window.iter_mut().zip(&self.sprites.window) {
                *pixel = *pixel & !inside | sprites & inside;
            }
        }
        for (index, layers) in [(1, second), (0, first)] {
            if control >> (13 + index) & 1 == 0 {
                continue;
            }
            let [top, bottom] = screen.window(index, true);
            let is_inside = if top <= bottom {
                (top..bottom).contains(&line)
            } else {
                line >= top || line < bottom
            };
            if !is_inside {
                continue;
            }
            let [left, right] = screen.window(index, false).map(|x| x as usize);
            if left == 0 && right == 0 {
                continue;
            }
            // An edge on the right at 0 means the end of the line.
            if left < right || right == 0 {
                let right = if right == 0 { WIDTH } else { right };
                self.window[left..right].fill(layers);
            } else {
                self.window[left..].fill(layers);
                self.window[..right].fill(layers);
            }
        }
    }

    pub fn add_background(
        &mut self,
        screen: &Screen,
        view: &View<'_>,
        index: usize,
        mode: u32,
        line: usize,
    ) {
        let first = screen_backgrounds::draw(screen, view, index, mode, line, &mut self.pixels);
        let Some(first) = first else {
            return;
        };
        let bit = 1 << (LAYER + index as u32);
        let pixels = &self.pixels[first..first + WIDTH];
        let targets = self.top.iter_mut().zip(&mut self.below).zip(&self.window);
        if self.keeps_below {
            for (((top, below), &window), &color) in targets.zip(pixels) {
                let is_there = color & 0x8000 != 0 && window & bit != 0;
                *below = if is_there { *top } else { *below };
                *top = if is_there { widen(color) | bit } else { *top };
            }
        } else {
            for (((top, _), &window), &color) in targets.zip(pixels) {
                let is_there = color & 0x8000 != 0 && window & bit != 0;
                *top = if is_there { widen(color) | bit } else { *top };
            }
        }
    }

    /// The 3D picture, moved to the left by `scroll`.
    pub fn add_solid(&mut self, solid: &[u32; WIDTH], scroll: usize) {
        const BIT: u32 = 1 << LAYER;
        self.has_own = true;
        for x in 0..WIDTH {
            let color = match solid.get((x + scroll) & 511) {
                Some(&color) if self.window[x] & BIT != 0 => color,
                _ => 0,
            };
            let alpha = color >> 24 & 31;
            if alpha == 0 {
                continue;
            }
            self.below[x] = self.top[x];
            self.top[x] = color & COLOR | BIT | OWN;
            self.solid_alpha[x] = alpha as u8;
        }
    }

    pub fn add_sprites(&mut self, priority: u32) {
        let sprites = &self.sprites;
        if sprites.priorities >> priority & 1 == 0 {
            return;
        }
        self.has_own |= sprites.blends;
        let priority = priority as u8;
        let targets = self.top.iter_mut().zip(&mut self.below).zip(&self.window);
        for (((top, below), &window), (&color, &note)) in
            targets.zip(sprites.colors.iter().zip(&sprites.notes))
        {
            let is_there = color & 0x8000 != 0 && note & 3 == priority && window & SPRITES != 0;
            let own = if note & BLENDS != 0 { OWN } else { 0 };
            *below = if is_there { *top } else { *below };
            *top = if is_there {
                widen(color) | SPRITES | own
            } else {
                *top
            };
        }
    }

    /// Blends, and leaves only colours in `top`.
    pub fn finish(&mut self, screen: &Screen) {
        let blend = screen.blend();
        let (first, second) = ((blend & 63) << LAYER, (blend >> 8 & 63) << LAYER);
        let shares = screen.shares();
        let share = screen.brightness();
        if self.has_own {
            for x in 0..WIDTH {
                let (top, below) = (self.top[x], self.below[x]);
                if top & OWN == 0 {
                    continue;
                }
                if below & second == 0 {
                    self.top[x] = top & !OWN;
                    continue;
                }
                let color = if top & SPRITES != 0 {
                    let note = u32::from(self.sprites.notes[x]) >> 3;
                    let shares = if note == 0 { shares } else { [note, 16 - note] };
                    mix(top, below, shares, 4)
                } else {
                    let alpha = u32::from(self.solid_alpha[x]);
                    blend_solid(top, below, alpha)
                };
                // No layer: nothing more happens to it.
                self.top[x] = color;
            }
        }
        let pixels = self.top.iter_mut().zip(&self.window);
        // The 3D picture goes by its own alpha only.
        let mixes = if self.has_solid {
            first & !(1 << LAYER)
        } else {
            first
        };
        match blend >> 6 & 3 {
            1 if first != 0 && second != 0 => {
                for ((top, &window), &below) in pixels.zip(&self.below) {
                    let blends = *top & mixes != 0 && below & second != 0 && window & EFFECTS != 0;
                    let mixed = mix(*top, below, shares, 4);
                    *top = if blends { mixed } else { *top } & COLOR;
                }
            }
            effect @ (2 | 3) if first != 0 && share != 0 => {
                for (top, &window) in pixels {
                    let applies = *top & first != 0 && window & EFFECTS != 0;
                    let color = *top & COLOR;
                    let changed = if effect == 2 {
                        lighten(color, share)
                    } else {
                        darken(color, share)
                    };
                    *top = if applies { changed } else { color };
                }
            }
            _ => self.top.iter_mut().for_each(|top| *top &= COLOR),
        }
    }
}
