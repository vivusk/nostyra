//! Composes one scanline: layers, windows, main and sub screen.

use crate::ppu::{Ppu, MAX_WIDTH, OBJ};

/// Room left and right of the picture for partly visible tiles.
pub const HALF_MARGIN: usize = 8;
const BUFFER: usize = MAX_WIDTH + 2 * HALF_MARGIN;
pub const WIDTH: usize = 256;

/// Layer ids stored in the low 3 bits of a depth.
pub const BACKDROP: u8 = 5;
const OBJ_NO_MATH: u8 = 6;

/// One layer's pixels: palette index and depth (0 = transparent). A depth is
/// `priority << 3 | layer id`, so comparing depths compares priorities.
pub struct LayerLine {
    pub colors: [u8; BUFFER],
    pub depths: [u8; BUFFER],
}

impl LayerLine {
    fn new() -> Self {
        Self {
            colors: [0; BUFFER],
            depths: [0; BUFFER],
        }
    }

    pub fn clear(&mut self) {
        self.colors.fill(0);
        self.depths.fill(0);
    }

    /// The 256 visible pixels of a normal-width line.
    fn visible(&self) -> Pixels<'_> {
        (part(&self.colors), part(&self.depths))
    }

    /// Repeats the first pixel of every `size` pixels.
    pub fn apply_mosaic(&mut self, size: usize, width: usize) {
        for buffer in [&mut self.colors, &mut self.depths] {
            for block in buffer[HALF_MARGIN..HALF_MARGIN + width].chunks_mut(size) {
                let first = block[0];
                block.fill(first);
            }
        }
    }
}

fn part(buffer: &[u8; BUFFER]) -> &[u8; WIDTH] {
    match buffer[HALF_MARGIN..].first_chunk() {
        Some(chunk) => chunk,
        None => unreachable!("the buffer is wider than the picture"),
    }
}

/// Colours and depths of 256 pixels.
type Pixels<'a> = (&'a [u8; WIDTH], &'a [u8; WIDTH]);

/// A finished screen (main or sub) before colour math.
pub struct Screen {
    pub colors: [u8; WIDTH],
    pub depths: [u8; WIDTH],
}

impl Screen {
    fn new() -> Self {
        Self {
            colors: [0; WIDTH],
            depths: [BACKDROP; WIDTH],
        }
    }

    /// Puts a layer's pixels where they are in front; `hidden` is 0xFF inside a window.
    fn merge(&mut self, (colors, depths): Pixels<'_>, hidden: Option<&[u8; WIDTH]>) {
        // Fixed-size arrays and selects instead of branches: this loop runs on SIMD lanes.
        let mut shown = *depths;
        if let Some(hidden) = hidden {
            for (depth, hidden) in shown.iter_mut().zip(hidden) {
                *depth &= !hidden;
            }
        }
        for x in 0..WIDTH {
            let front = shown[x] > self.depths[x];
            self.colors[x] = if front { colors[x] } else { self.colors[x] };
            self.depths[x] = if front { shown[x] } else { self.depths[x] };
        }
    }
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
            return;
        }
        let (mut main, mut sub) = (Screen::new(), Screen::new());
        let layers = self.main_layers
            | if self.needs_sub_screen() {
                self.sub_layers
            } else {
                0
            };
        let mut pixels = self
            .scratch
            .take()
            .unwrap_or_else(|| Box::new(LayerLine::new()));
        for layer in (0..4).filter(|layer| layers >> layer & 1 != 0) {
            self.compose_background(layer, line, &mut pixels, &mut main, &mut sub);
        }
        if layers >> OBJ & 1 != 0 {
            let depths = [3u8, 6, 9, 12].map(|priority| priority << 3);
            if self.draw_sprites(depths, OBJ_NO_MATH, OBJ as u8, &mut pixels) {
                let visible = pixels.visible();
                self.merge_layer(OBJ, visible, visible, &mut main, &mut sub);
            }
        }
        self.scratch = Some(pixels);
        self.finish_line(row, &main, &sub);
    }

    fn compose_background(
        &self,
        layer: usize,
        line: u16,
        pixels: &mut LayerLine,
        main: &mut Screen,
        sub: &mut Screen,
    ) {
        let depth = DEPTHS[usize::from(self.mode)][layer];
        let extended = self.mode == 7 && layer == 1;
        if depth == 0 || extended && self.display_settings & 0x40 == 0 {
            return;
        }
        let priorities = self.priorities(layer).map(|p| p << 3 | layer as u8);
        if self.mode == 7 {
            self.draw_mode7(extended, priorities, pixels, line);
        } else {
            self.draw_background(layer, depth, priorities, pixels, line);
        }
        if matches!(self.mode, 5 | 6) {
            // 512 pixels: even ones belong to the sub screen, odd ones to the main one.
            let pick = |buffer: &[u8; BUFFER], odd: usize| -> [u8; WIDTH] {
                std::array::from_fn(|x| buffer[HALF_MARGIN + x * 2 + odd])
            };
            let even = (pick(&pixels.colors, 0), pick(&pixels.depths, 0));
            let odd = (pick(&pixels.colors, 1), pick(&pixels.depths, 1));
            self.merge_layer(layer, (&odd.0, &odd.1), (&even.0, &even.1), main, sub);
        } else {
            let visible = pixels.visible();
            self.merge_layer(layer, visible, visible, main, sub);
        }
    }

    /// Priority of a background's tiles without / with the priority bit; sprites use
    /// 3, 6, 9 and 12.
    fn priorities(&self, layer: usize) -> [u8; 2] {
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

    fn merge_layer(
        &self,
        layer: usize,
        for_main: Pixels<'_>,
        for_sub: Pixels<'_>,
        main: &mut Screen,
        sub: &mut Screen,
    ) {
        let bit = 1 << layer;
        let window = if (self.main_windowed | self.sub_windowed) & bit != 0 {
            self.window_mask(layer)
        } else {
            None
        };
        let hidden = |enabled: u8| window.as_ref().filter(|_| enabled & bit != 0);
        if self.main_layers & bit != 0 {
            main.merge(for_main, hidden(self.main_windowed));
        }
        if self.sub_layers & bit != 0 && self.needs_sub_screen() {
            sub.merge(for_sub, hidden(self.sub_windowed));
        }
    }

    /// 0xFF for every pixel inside the layer's combined windows, `None` if it has none.
    pub fn window_mask(&self, layer: usize) -> Option<[u8; WIDTH]> {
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

fn span(left: u8, right: u8, inverted: bool) -> [u8; WIDTH] {
    let (inside, outside) = if inverted { (0, 0xFF) } else { (0xFF, 0) };
    let mut mask = [outside; WIDTH];
    if left <= right {
        mask[usize::from(left)..=usize::from(right)].fill(inside);
    }
    mask
}
