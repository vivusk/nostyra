//! Pieces of video memory: filling, copying, and moving from and to the program.

use nostyra_core_kit::state_fields;

use crate::gpu::{Gpu, Phase};
use crate::paint::{pack, HEIGHT, MASK, WIDTH};

/// A transfer in progress.
#[derive(Default, Clone, Copy)]
pub struct Transfer {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    column: u32,
    line: u32,
}
state_fields!(Transfer: x, y, width, height, column, line);

impl Transfer {
    fn new(place: u32, size: u32) -> Self {
        Self {
            x: place & 0x3FF,
            y: place >> 16 & 0x1FF,
            width: (size.wrapping_sub(1) & 0x3FF) + 1,
            height: ((size >> 16).wrapping_sub(1) & 0x1FF) + 1,
            column: 0,
            line: 0,
        }
    }

    /// Goes on to the next pixel and returns the index of this one, or `None` at the end.
    fn next(&mut self) -> Option<usize> {
        if self.line >= self.height {
            return None;
        }
        let at = index(self.x + self.column, self.y + self.line);
        self.column += 1;
        if self.column >= self.width {
            self.column = 0;
            self.line += 1;
        }
        Some(at)
    }

    fn is_over(&self) -> bool {
        self.line >= self.height
    }

    pub fn repair(&mut self) {
        self.x &= 0x3FF;
        self.y &= 0x1FF;
        self.width = self.width.min(WIDTH as u32);
        self.height = self.height.min(HEIGHT as u32);
        self.column = self.column.min(self.width);
    }
}

/// Coordinates wrap around at the edges.
fn index(x: u32, y: u32) -> usize {
    (y as usize & (HEIGHT - 1)) * WIDTH + (x as usize & (WIDTH - 1))
}

impl Gpu {
    /// Returns how many pixels that takes the time of.
    pub(crate) fn fill(&mut self) -> u32 {
        let [color, place, size, ..] = self.command;
        let color = pack([color & 0xFF, color >> 8 & 0xFF, color >> 16 & 0xFF]);
        let (x, y) = (place & 0x3F0, place >> 16 & 0x1FF);
        let width = (size & 0x3FF).next_multiple_of(16);
        let height = size >> 16 & 0x1FF;
        let skipped = self.skipped_lines();
        for line in y..y + height {
            if skipped == Some(line as i32 & 1) {
                continue;
            }
            let row = index(0, line);
            let row = &mut self.vram[row..row + WIDTH];
            let end = (x + width) as usize;
            row[x as usize..end.min(WIDTH)].fill(color);
            row[..end.saturating_sub(WIDTH)].fill(color);
        }
        width * height
    }

    pub(crate) fn copy(&mut self) -> u32 {
        let [_, from, to, size, ..] = self.command;
        let (from, to) = (Transfer::new(from, size), Transfer::new(to, size));
        let (set, checks) = self.masking();
        // Pixels are read before others are written, so overlapping rows come out whole.
        let mut row = [0; WIDTH];
        for line in 0..to.height {
            let row = &mut row[..to.width as usize];
            for (pixel, x) in row.iter_mut().zip(from.x..) {
                *pixel = self.vram[index(x, from.y + line)];
            }
            for (pixel, x) in row.iter().zip(to.x..) {
                let at = index(x, to.y + line);
                if !checks || self.vram[at] & MASK == 0 {
                    self.vram[at] = pixel | set;
                }
            }
        }
        to.width * to.height
    }

    pub(crate) fn start_transfer(&mut self, phase: Phase) {
        self.transfer = Transfer::new(self.command[1], self.command[2]);
        self.phase = phase;
    }

    /// Two pixels from the program.
    pub(crate) fn receive(&mut self, word: u32) {
        let (set, checks) = self.masking();
        for pixel in [word as u16, (word >> 16) as u16] {
            if let Some(at) = self.transfer.next() {
                if !checks || self.vram[at] & MASK == 0 {
                    self.vram[at] = pixel | set;
                }
            }
        }
        if self.transfer.is_over() {
            self.phase = Phase::Command;
        }
    }

    /// Two pixels for the program.
    pub(crate) fn send(&mut self) -> u32 {
        let mut pixel = || {
            self.transfer
                .next()
                .map_or(0, |at| u32::from(self.vram[at]))
        };
        let word = pixel() | pixel() << 16;
        if self.transfer.is_over() {
            self.phase = Phase::Command;
        }
        word
    }
}
