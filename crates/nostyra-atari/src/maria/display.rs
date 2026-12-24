//! What is on the screen: a line of cells turned into colours while the program may change
//! them.

use super::dma::{Line, CELLS};
use super::{GRAY, LINE, PICTURE, READ_MODE};

pub const WIDTH: usize = 2 * CELLS;
/// The most lines a picture has.
pub const HEIGHT: usize = 292;

/// What a cell looks like for each value it can have.
type Look = [[u32; 2]; 32];

/// A line as it was drawn the last time: most look the same in every frame.
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    cells: [u8; CELLS],
    colors: [u8; 32],
    mode: u8,
}

const NEVER: Drawn = Drawn {
    cells: [0xFF; CELLS],
    colors: [0; 32],
    mode: 0,
};

pub struct Display {
    pub pixels: Box<[u32]>,
    drawn: Box<[Drawn]>,
    palette: Box<[u32; 256]>,
    /// First line of the frame that shows, and how many do.
    pub top: i32,
    pub height: usize,
    /// The line of the frame that is on the screen, and how many of its cells are done.
    line: i32,
    done: usize,
    shown: Box<Line>,
    pub fetched: Box<Line>,
    look: Look,
    look_is_for: ([u8; 32], u8),
}

impl Display {
    pub fn new() -> Self {
        Self {
            pixels: vec![0; WIDTH * HEIGHT].into_boxed_slice(),
            drawn: vec![NEVER; HEIGHT].into_boxed_slice(),
            palette: Box::new([0; 256]),
            top: 0,
            height: HEIGHT,
            line: 0,
            done: 0,
            shown: Box::new([0; 260]),
            fetched: Box::new([0; 260]),
            look: [[0; 2]; 32],
            look_is_for: ([0; 32], 0xFF),
        }
    }

    pub fn set_palette(&mut self, palette: [u32; 256]) {
        *self.palette = palette;
        self.drawn.fill(NEVER);
        self.look_is_for.1 = 0xFF;
    }

    fn row(&self, line: i32) -> Option<usize> {
        let row = usize::try_from(line - self.top).ok()?;
        (row < self.height).then_some(row)
    }

    pub fn shows(&self, line: i32) -> bool {
        self.row(line).is_some()
    }

    /// Finishes the line on the screen; the one that was fetched meanwhile is next.
    pub fn next_line(&mut self, line: i32, colors: &[u8; 32], control: u8) {
        self.draw_to(CELLS, colors, control);
        std::mem::swap(&mut self.shown, &mut self.fetched);
        self.line = line;
        self.done = 0;
    }

    /// Something that all of the line shares is about to change.
    pub fn catch_up(&mut self, time: i32, colors: &[u8; 32], control: u8) {
        let x = (time - self.line * LINE - PICTURE) / 2;
        self.draw_to(x.clamp(0, CELLS as i32) as usize, colors, control);
    }

    fn draw_to(&mut self, end: usize, colors: &[u8; 32], control: u8) {
        let Some(row) = self.row(self.line) else {
            return;
        };
        let begin = self.done;
        if begin >= end {
            return;
        }
        self.done = end;
        let mode = control & (GRAY | READ_MODE);
        let mut cells = [0; CELLS];
        cells.copy_from_slice(&self.shown[..CELLS]);
        if begin == 0 && end == CELLS {
            let new = Drawn {
                cells,
                colors: *colors,
                mode,
            };
            if self.drawn[row] == new {
                return;
            }
            self.drawn[row] = new;
        } else {
            self.drawn[row] = NEVER;
        }
        if self.look_is_for != (*colors, mode) {
            self.look_is_for = (*colors, mode);
            self.look = look(&self.palette, colors, mode);
        }
        let pixels = &mut self.pixels[row * WIDTH..][..WIDTH];
        let pairs = &mut pixels.as_chunks_mut::<2>().0[begin..end];
        for (pair, cell) in pairs.iter_mut().zip(&cells[begin..end]) {
            *pair = self.look[usize::from(cell & 31)];
        }
    }
}

/// The two pixels for each palette and two bits of colour.
fn look(palette: &[u32; 256], colors: &[u8; 32], mode: u8) -> Look {
    let gray = if mode & GRAY != 0 { 0x0F } else { 0xFF };
    let color = |palette_number: usize, color: usize| {
        // Colour 0 of every palette is the background.
        let register = if color == 0 {
            0
        } else {
            4 * palette_number + color
        };
        palette[usize::from(colors[register] & gray)]
    };
    std::array::from_fn(|cell| {
        let (number, high, low) = (cell >> 2, cell >> 1 & 1, cell & 1);
        match mode & READ_MODE {
            // Two pixels of one bit each, which picks between background and colour 2.
            3 => [color(number, 2 * high), color(number, 2 * low)],
            // The lower bits of the palette's number are those of the colours.
            2 => [
                color(number & 4, 2 * high + (number >> 1 & 1)),
                color(number & 4, 2 * low + (number & 1)),
            ],
            _ => [color(number, cell & 3); 2],
        }
    })
}
