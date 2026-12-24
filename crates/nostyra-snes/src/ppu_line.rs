//! Composes one scanline: layers, windows, main and sub screen.

use crate::ppu::{Ppu, MAX_WIDTH, OBJ};
use crate::ppu_reuse::Sources;
use crate::ppu_tile_lines::TileLines;

/// Room left and right of the picture for partly visible tiles.
pub const HALF_MARGIN: usize = 8;
const BUFFER: usize = MAX_WIDTH + 2 * HALF_MARGIN;
pub const WIDTH: usize = 256;

// A pixel is one number, so the greater of two is the one in front:
// bits 11-14 priority, bit 10 takes part in colour math, bit 9 is from BG1, bits 0-7 colour.
// Transparent pixels are 0 there, which is behind everything.
pub const TAKES_MATH: u16 = 0x400;
/// Only BG1 can have direct colours.
pub const FROM_BG1: u16 = 0x200;
pub const BACKDROP: u16 = 0x800;

/// The pixel bits for a layer's `level` of 1-13, all in front of the backdrop.
pub const fn priority(level: u16) -> u16 {
    (level + 1) << 11
}

/// One layer's pixels.
pub struct LayerLine {
    pub pixels: [u16; BUFFER],
}

impl LayerLine {
    pub fn clear(&mut self) {
        self.pixels.fill(0);
    }

    /// The 256 visible pixels of a normal-width line.
    pub fn visible(&self) -> &Pixels {
        match self.pixels[HALF_MARGIN..].first_chunk() {
            Some(chunk) => chunk,
            None => unreachable!("the buffer is wider than the picture"),
        }
    }

    /// Repeats the first pixel of every `size` pixels.
    pub fn apply_mosaic(&mut self, size: usize, width: usize) {
        for block in self.pixels[HALF_MARGIN..HALF_MARGIN + width].chunks_mut(size) {
            let first = block[0];
            block.fill(first);
        }
    }
}

/// What drawing needs besides the registers and memories, kept between lines.
pub struct Scratch {
    pub line: LayerLine,
    pub tiles: TileLines,
}

impl Scratch {
    fn new() -> Self {
        Self {
            line: LayerLine {
                pixels: [0; BUFFER],
            },
            tiles: TileLines::new(),
        }
    }
}

/// 256 pixels, or as many masks.
pub type Pixels = [u16; WIDTH];

/// Puts a layer's pixels where they are in front of the `screen`. `hidden` is all ones
/// inside a window, `mark` is added to every pixel of the layer.
fn merge(screen: &mut Pixels, layer: &Pixels, hidden: Option<&Pixels>, mark: u16) {
    // Signed, because plain SSE2 has no other maximum. All pixels are positive.
    let front = |a: u16, b: u16| (a as i16).max(b as i16) as u16;
    if let Some(hidden) = hidden {
        for ((pixel, &new), hidden) in screen.iter_mut().zip(layer).zip(hidden) {
            *pixel = front(*pixel, new & !hidden | mark);
        }
    } else {
        for (pixel, &new) in screen.iter_mut().zip(layer) {
            *pixel = front(*pixel, new | mark);
        }
    }
}

/// The finished screens before colour math.
pub struct Screens {
    pub main: Pixels,
    pub sub: Pixels,
}

/// Bit depth of BG1-4 in each mode.
const DEPTHS: [[usize; 4]; 8] = [
    [2, 2, 2, 2],
    [4, 4, 2, 0],
    [4, 4, 0, 0],
    [8, 4, 0, 0],
    [8, 2, 0, 0],
    [4, 2, 0, 0],
    [4, 0, 0, 0],
    [8, 8, 0, 0],
];

impl Ppu {
    /// Draws scanline `line` (1-based, as the beam counts) into the frame.
    pub fn draw_line(&mut self, line: u16) {
        if !self.render {
            return;
        }
        let row = usize::from(line - 1);
        if self.blank || self.brightness == 0 {
            self.frame[row * MAX_WIDTH..][..MAX_WIDTH].fill(0);
            self.drawn.forget(row);
            return;
        }
        let layers = self.main_layers
            | if self.needs_sub_screen() {
                self.sub_layers
            } else {
                0
            };
        if self.reuse_line(row, layers) {
            return;
        }
        let mut sources = Sources::default();
        let earlier_overflow = std::mem::take(&mut self.sprite_overflow);
        let mut screens = Screens {
            main: [BACKDROP | self.math_mark(5); WIDTH],
            sub: [BACKDROP; WIDTH],
        };
        let mut scratch = self
            .scratch
            .take()
            .unwrap_or_else(|| Box::new(Scratch::new()));
        for layer in (0..4).filter(|layer| layers >> layer & 1 != 0) {
            self.compose_background(layer, line, &mut scratch, &mut screens, &mut sources);
        }
        if layers >> OBJ & 1 != 0 && self.draw_sprites(&mut scratch.line, &mut sources) {
            let visible = scratch.line.visible();
            self.merge_layer(OBJ, visible, visible, &mut screens);
        }
        self.scratch = Some(scratch);
        self.finish_line(row, &screens);
        self.remember_line(row, sources, self.sprite_overflow);
        self.sprite_overflow |= earlier_overflow;
    }

    fn compose_background(
        &self,
        layer: usize,
        line: u16,
        scratch: &mut Scratch,
        screens: &mut Screens,
        sources: &mut Sources,
    ) {
        let depth = DEPTHS[usize::from(self.mode)][layer];
        let extended = self.mode == 7 && layer == 1;
        if depth == 0 || extended && self.display_settings & 0x40 == 0 {
            return;
        }
        let bg1 = if layer == 0 { FROM_BG1 } else { 0 };
        let priorities = self.priorities(layer).map(|level| priority(level) | bg1);
        let visible = if self.mode == 7 {
            self.draw_mode7(extended, priorities, &mut scratch.line, line);
            sources.add(Sources {
                blocks: 0xFFFF_FFFF,
                palettes: 0xFFFF,
            });
            Some(scratch.line.visible())
        } else {
            match depth {
                2 => self.draw_tiles::<2>(layer, priorities, scratch, line, sources),
                4 => self.draw_tiles::<4>(layer, priorities, scratch, line, sources),
                _ => self.draw_tiles::<8>(layer, priorities, scratch, line, sources),
            }
        };
        if let Some(visible) = visible {
            self.merge_layer(layer, visible, visible, screens);
        } else {
            // 512 pixels: even ones belong to the sub screen, odd ones to the main one.
            let pick = |odd: usize| -> Pixels {
                std::array::from_fn(|x| scratch.line.pixels[HALF_MARGIN + x * 2 + odd])
            };
            self.merge_layer(layer, &pick(1), &pick(0), screens);
        }
    }

    /// Priority of a background's tiles without / with the priority bit; sprites use
    /// 3, 6, 9 and 12.
    fn priorities(&self, layer: usize) -> [u16; 2] {
        match (self.mode, layer) {
            (0 | 1, 0) => [8, 11],
            (0 | 1, 1) => [7, 10],
            (1, 2) if self.bg3_on_top => [2, 13],
            (0 | 1, 2) => [2, 5],
            (0 | 1, _) => [1, 4],
            (7, 0) => [5, 5],
            (_, 0) => [5, 11],
            _ => [2, 8],
        }
    }

    /// `TAKES_MATH` if colour math is on for the layer (5: backdrop).
    fn math_mark(&self, layer: usize) -> u16 {
        u16::from(self.math_layers >> layer & 1) * TAKES_MATH
    }

    fn merge_layer(
        &self,
        layer: usize,
        for_main: &Pixels,
        for_sub: &Pixels,
        screens: &mut Screens,
    ) {
        let bit = 1 << layer;
        let window = if (self.main_windowed | self.sub_windowed) & bit != 0 {
            self.window_mask(layer)
        } else {
            None
        };
        let hidden = |enabled: u8| window.as_ref().filter(|_| enabled & bit != 0);
        if self.main_layers & bit != 0 {
            // Sprites bring their own marks, because it depends on their palette.
            let mark = if layer == OBJ {
                0
            } else {
                self.math_mark(layer)
            };
            merge(
                &mut screens.main,
                for_main,
                hidden(self.main_windowed),
                mark,
            );
        }
        if self.sub_layers & bit != 0 && self.needs_sub_screen() {
            merge(&mut screens.sub, for_sub, hidden(self.sub_windowed), 0);
        }
    }

    /// All ones for every pixel inside the layer's combined windows, `None` if it has none.
    pub fn window_mask(&self, layer: usize) -> Option<Pixels> {
        let rule = self.windows[layer];
        let [left1, right1, left2, right2] = self.window_edges;
        let first = (rule.enable & 2 != 0).then(|| span(left1, right1, rule.enable & 1 != 0));
        let second = (rule.enable & 8 != 0).then(|| span(left2, right2, rule.enable & 4 != 0));
        let (Some(mut mask), Some(other)) = (first, second) else {
            return first.or(second);
        };
        for (a, b) in mask.iter_mut().zip(other) {
            *a = match rule.logic {
                0 => *a | b,
                1 => *a & b,
                2 => *a ^ b,
                _ => !(*a ^ b),
            };
        }
        Some(mask)
    }
}

fn span(left: u8, right: u8, inverted: bool) -> Pixels {
    let (inside, outside) = if inverted { (0, 0xFFFF) } else { (0xFFFF, 0) };
    let mut mask = [outside; WIDTH];
    if left <= right {
        mask[usize::from(left)..=usize::from(right)].fill(inside);
    }
    mask
}
