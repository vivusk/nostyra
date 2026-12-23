//! Colour math, brightness and conversion to XRGB8888.

use crate::ppu::{Ppu, MAX_WIDTH};
use crate::ppu_line::{Screen, BACKDROP, WIDTH};

const CHANNEL_LOW_BITS: u16 = 0x0421;
const CHANNEL_CARRIES: u16 = 0x8420;

// The per-channel arithmetic below stays in 16 bits so that a line fits SIMD lanes. Bit 15
// of a palette colour is always clear.

/// Adds two 15-bit colours per channel, saturating.
#[inline(always)]
fn add(a: u16, b: u16) -> u16 {
    let sum = a.wrapping_add(b);
    let carries = sum.wrapping_sub((a ^ b) & CHANNEL_LOW_BITS) & CHANNEL_CARRIES;
    (sum.wrapping_sub(carries) | carries.wrapping_sub(carries >> 5)) & 0x7FFF
}

#[inline(always)]
fn add_half(a: u16, b: u16) -> u16 {
    a.wrapping_add(b).wrapping_sub((a ^ b) & CHANNEL_LOW_BITS) >> 1
}

/// Subtracts per channel, stopping at zero.
#[inline(always)]
fn subtract(a: u16, b: u16) -> u16 {
    let difference = a.wrapping_add(CHANNEL_CARRIES).wrapping_sub(b);
    let kept = difference.wrapping_sub((a ^ b) & CHANNEL_CARRIES) & CHANNEL_CARRIES;
    difference.wrapping_sub(kept) & kept.wrapping_sub(kept >> 5) & 0x7FFF
}

/// Converts a line of colours under a master brightness of 1-15. Scaling the 8-bit value keeps
/// fades smoother than the 32 levels of the palette.
fn to_rgb<const N: usize>(colors: &[u16; N], brightness: u8, target: &mut [u32; N]) {
    // x / 15 for x <= 255 × 15, as a multiplication.
    let scale = u32::from(brightness) * 0x1112;
    for (pixel, &color) in target.iter_mut().zip(colors) {
        let color = u32::from(color);
        let channel = |shift: u32| {
            let value = color >> shift & 0x1F;
            ((value << 3 | value >> 2) * scale) >> 16
        };
        *pixel = channel(0) << 16 | channel(5) << 8 | channel(10);
    }
}

/// Direct colour: the 8-bit pixel is BBGGGRRR.
fn direct_color(pixel: u8) -> u16 {
    let p = u16::from(pixel);
    (p & 7) << 2 | (p >> 3 & 7) << 7 | (p >> 6) << 13
}

/// All-ones or zero, for selecting without branches.
#[inline(always)]
fn mask(condition: bool) -> u16 {
    if condition {
        0xFFFF
    } else {
        0
    }
}

type Line = [u16; WIDTH];

impl Ppu {
    /// Palette lookup of a screen's pixels.
    fn colors_of(&self, screen: &Screen) -> Line {
        let mut colors = [0; WIDTH];
        for (color, &index) in colors.iter_mut().zip(&screen.colors) {
            *color = self.palette[usize::from(index)];
        }
        if self.math_control & 1 != 0 && matches!(self.mode, 3 | 4 | 7) {
            for (x, color) in colors.iter_mut().enumerate() {
                let depth = screen.depths[x];
                if depth & 7 == 0 && depth != 0 {
                    *color = direct_color(screen.colors[x]);
                }
            }
        }
        colors
    }

    pub(crate) fn finish_line(&mut self, row: usize, main: &Screen, sub: &Screen) {
        let wide = self.is_wide();
        self.wide_lines[row] = wide;
        let mut colors = self.colors_of(main);
        let clipped = self.math_control >> 6 != 0;
        if clipped || self.uses_math() {
            self.blend(&mut colors, main, sub);
        }
        let mut pixels = [0; WIDTH];
        to_rgb(&colors, self.brightness, &mut pixels);
        let line = row * MAX_WIDTH..(row + 1) * MAX_WIDTH;
        if !wide {
            self.frame[line][..WIDTH].copy_from_slice(&pixels);
            return;
        }
        let mut even = [0; WIDTH];
        let sub_colors = self.colors_of(sub);
        to_rgb(&sub_colors, self.brightness, &mut even);
        for (pair, (even, odd)) in self.frame[line]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(even.iter().zip(pixels))
        {
            *pair = [*even, odd];
        }
    }

    fn is_wide(&self) -> bool {
        matches!(self.mode, 5 | 6) || self.display_settings & 8 != 0
    }

    /// Whether the settings let colour math touch any pixel.
    fn uses_math(&self) -> bool {
        self.math_layers & 0x3F != 0 && self.math_control >> 4 & 3 != 3
    }

    /// The sub screen only shows through colour math or hi-res.
    pub(crate) fn needs_sub_screen(&self) -> bool {
        self.is_wide() || self.math_control & 2 != 0 && self.uses_math()
    }

    /// Applies the colour window and colour math to the main screen's colours.
    fn blend(&self, colors: &mut Line, main: &Screen, sub: &Screen) {
        let window = self.window_mask(5).unwrap_or([0; WIDTH]);
        // 0xFF where a setting (never / outside / inside / always) applies.
        let region = |setting: u8| -> [u8; WIDTH] {
            match setting & 3 {
                0 => [0; WIDTH],
                1 => window.map(|inside| !inside),
                2 => window,
                _ => [0xFF; WIDTH],
            }
        };
        let black = region(self.math_control >> 6);
        for (color, black) in colors.iter_mut().zip(&black) {
            *color &= !mask(*black != 0);
        }
        if !self.uses_math() {
            return;
        }
        let mut active = [0u8; WIDTH];
        for layer in (0..=BACKDROP).filter(|layer| self.math_layers >> layer & 1 != 0) {
            for (active, depth) in active.iter_mut().zip(&main.depths) {
                *active |= if depth & 7 == layer { 0xFF } else { 0 };
            }
        }
        for (active, prevented) in active.iter_mut().zip(region(self.math_control >> 4)) {
            *active &= !prevented;
        }
        if active == [0; WIDTH] {
            return;
        }
        // Halving is skipped where there is nothing to average with.
        let mut half = if self.math_layers & 0x40 != 0 {
            black.map(|b| !b)
        } else {
            [0; WIDTH]
        };
        let mut other = [self.fixed_color; WIDTH];
        if self.math_control & 2 != 0 {
            let sub_colors = self.colors_of(sub);
            for x in 0..WIDTH {
                let empty = sub.depths[x] == BACKDROP;
                half[x] &= if empty { 0 } else { 0xFF };
                other[x] = if empty { other[x] } else { sub_colors[x] };
            }
        }
        let active = active.map(|a| mask(a != 0));
        let half = half.map(|h| mask(h != 0));
        let subtracting = self.math_layers & 0x80 != 0;
        for x in 0..WIDTH {
            let (a, b) = (colors[x], other[x]);
            let (full, halved) = if subtracting {
                let difference = subtract(a, b);
                (difference, difference >> 1 & 0x3DEF)
            } else {
                (add(a, b), add_half(a, b))
            };
            let result = full & !half[x] | halved & half[x];
            colors[x] = a & !active[x] | result & active[x];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_math_matches_per_channel_arithmetic() {
        let split = |c: u16| [c & 31, c >> 5 & 31, c >> 10 & 31];
        let join = |[r, g, b]: [u16; 3]| r | g << 5 | b << 10;
        let mut seed = 1u32;
        for _ in 0..20_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (a, b) = ((seed >> 16) as u16 & 0x7FFF, seed as u16 & 0x7FFF);
            let (x, y) = (split(a), split(b));
            let per = |f: fn(u16, u16) -> u16| join(std::array::from_fn(|i| f(x[i], y[i])));
            assert_eq!(add(a, b), per(|p, q| (p + q).min(31)));
            assert_eq!(add_half(a, b), per(|p, q| (p + q) / 2));
            assert_eq!(subtract(a, b), per(|p, q| p.saturating_sub(q)));
        }
    }

    #[test]
    fn brightness_scales_the_full_range() {
        for level in 0..32u16 {
            for brightness in 1..16u8 {
                let mut pixel = [0];
                to_rgb(&[level], brightness, &mut pixel);
                let value = u32::from(level << 3 | level >> 2);
                assert_eq!(pixel[0] >> 16, value * u32::from(brightness) / 15);
            }
        }
    }
}
