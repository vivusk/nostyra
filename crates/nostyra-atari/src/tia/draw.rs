//! From bits per object to coloured pixels.

use super::line_bits::LineBits;
use super::{Tia, BALL, FIELD_FIRST, M0, M1, P0, P1, SCORE};

pub const WIDTH: usize = 160;
/// The most lines a picture has.
pub const HEIGHT: usize = 288;
const GROUPS: usize = WIDTH / 8;

/// Eight pixels, a byte each, from eight bits.
static SPREAD: [u64; 256] = {
    let mut table = [0; 256];
    let mut bits = 0;
    while bits < 256 {
        let mut pixel = 0;
        while pixel < 8 {
            if bits >> pixel & 1 != 0 {
                table[bits] |= 0xFF << (8 * pixel);
            }
            pixel += 1;
        }
        bits += 1;
    }
    table
};

type Line = [u64; GROUPS];

/// The picture. Lines are kept as TIA colours, too: most are the same as in the last frame.
pub struct Screen {
    pub pixels: Box<[u32]>,
    lines: Box<[Line]>,
    line: Line,
    palette: [u32; 128],
    /// First line of the frame that shows, and how many do.
    pub top: i32,
    pub height: usize,
    /// Draw this frame.
    pub render: bool,
    pub blank: bool,
    /// Lines that the last frame had.
    pub frame_lines: i32,
}

impl Screen {
    pub fn new() -> Self {
        let mut screen = Self {
            pixels: vec![0; WIDTH * HEIGHT].into_boxed_slice(),
            lines: vec![[0; GROUPS]; HEIGHT].into_boxed_slice(),
            line: [0; GROUPS],
            palette: [0; 128],
            top: 0,
            height: HEIGHT,
            render: true,
            blank: false,
            frame_lines: 0,
        };
        screen.set_palette([0; 128]);
        screen
    }

    pub fn set_palette(&mut self, palette: [u32; 128]) {
        self.palette = palette;
        self.pixels.fill(palette[0]);
        self.lines.fill([0; GROUPS]);
    }

    fn row(&self, line: i32) -> Option<usize> {
        let row = usize::try_from(line - self.top).ok()?;
        (row < self.height).then_some(row)
    }

    #[inline(always)]
    pub fn wants(&self, line: i32) -> bool {
        self.render && self.row(line).is_some()
    }

    /// The picture begins eight pixels late in this line.
    pub fn begin_late(&mut self) {
        self.line[0] = 0;
    }

    pub fn finish_line(&mut self, line: i32) {
        if self.render {
            if let Some(row) = self.row(line) {
                self.show(row, self.line);
            }
        }
    }

    /// Lines that the frame did not have are black.
    pub fn finish_frame(&mut self, lines: i32) {
        self.frame_lines = lines;
        if self.render {
            let from = (lines - self.top).clamp(0, self.height as i32) as usize;
            for row in from..self.height {
                self.show(row, [0; GROUPS]);
            }
        }
    }

    #[inline(always)]
    fn show(&mut self, row: usize, line: Line) {
        if self.lines[row] == line {
            return;
        }
        self.lines[row] = line;
        let pixels = &mut self.pixels[row * WIDTH..][..WIDTH];
        for (pixels, colors) in pixels.as_chunks_mut::<8>().0.iter_mut().zip(line) {
            for (pixel, color) in pixels.iter_mut().zip(colors.to_le_bytes()) {
                *pixel = self.palette[usize::from(color >> 1)];
            }
        }
    }
}

impl Tia {
    pub(super) fn draw(&mut self, shown: &[LineBits; 5], range: LineBits) {
        let paint = |under: u64, bits: usize, color: u64| {
            let mask = SPREAD[bits];
            under & !mask | color & mask
        };
        let [color0, color1, field, back] = self
            .colors
            .map(|color| u64::from(color) * 0x0101_0101_0101_0101);
        let front = shown[P0].or(shown[M0]);
        let behind = shown[P1].or(shown[M1]);
        let field_first = self.control & FIELD_FIRST != 0;
        let score = self.control & (SCORE | FIELD_FIRST) == SCORE;
        let blank = self.screen.blank;
        for group in 0..GROUPS {
            let wanted = range.group(group);
            if wanted == 0 {
                continue;
            }
            let mut pixels = 0;
            if !blank {
                let mut behind = behind.group(group);
                let mut front = front.group(group);
                let mut low = self.field_bits.group(group);
                let ball = shown[BALL].group(group);
                if score {
                    // Each half of the playfield counts as a part of one of the players.
                    if group < GROUPS / 2 {
                        front |= low;
                    } else {
                        behind |= low;
                    }
                    low = 0;
                }
                low |= ball;
                pixels = if field_first {
                    let pixels = paint(back, behind, color1);
                    paint(paint(pixels, front, color0), low, field)
                } else {
                    let pixels = paint(back, low, field);
                    paint(paint(pixels, behind, color1), front, color0)
                };
            }
            let line = &mut self.screen.line[group];
            *line = paint(*line, wanted, pixels);
        }
    }
}
