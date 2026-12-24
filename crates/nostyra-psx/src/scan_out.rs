//! The picture as the television shows it.

use crate::gpu::{status, Gpu};
use crate::paint::{HEIGHT, WIDTH};

pub const MAX_WIDTH: usize = 640;
pub const MAX_HEIGHT: usize = 576;

/// The part of the picture that is on display.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct View {
    pub width: usize,
    pub height: usize,
    /// Pixels per line that come from video memory; the others are black.
    columns: usize,
}

fn widen(color: u16) -> u32 {
    let color = u32::from(color);
    let channel = |shift: u32| {
        let value = color >> shift & 31;
        value << 3 | value >> 2
    };
    channel(0) << 16 | channel(5) << 8 | channel(10)
}

impl Gpu {
    pub fn view(&self) -> View {
        let nominal = if self.beam.divider == 7 {
            368
        } else {
            2560 / self.beam.divider as usize
        };
        let [left, right] = self.beam.horizontal;
        let columns = (right.saturating_sub(left) / self.beam.divider + 2) as usize & !3;
        let [top, bottom] = self.beam.vertical;
        let lines = bottom
            .saturating_sub(top)
            .clamp(1, if self.beam.pal { 288 } else { 240 });
        View {
            width: columns.clamp(nominal, MAX_WIDTH),
            height: lines as usize * if self.is_full_height() { 2 } else { 1 },
            columns: columns.min(MAX_WIDTH),
        }
    }

    fn is_full_height(&self) -> bool {
        self.status & 1 << 19 != 0 && self.beam.interlaced
    }

    /// Writes the picture as XRGB8888, without gaps between lines.
    pub fn scan_out(&self, pixels: &mut Vec<u32>) -> View {
        let view = self.view();
        pixels.clear();
        pixels.resize(view.width * view.height, 0);
        if self.status & status::DISPLAY_OFF != 0 {
            return view;
        }
        let margin = (view.width - view.columns) / 2;
        let first = (self.display & 0x3FF) as usize;
        let top = (self.display >> 10 & 0x1FF) as usize;
        for (y, line) in pixels.chunks_exact_mut(view.width).enumerate() {
            let row = ((top + y) & (HEIGHT - 1)) * WIDTH;
            let row = &self.vram[row..row + WIDTH];
            let line = &mut line[margin..margin + view.columns];
            if self.status & 1 << 21 != 0 {
                // 24 bits: three bytes per pixel.
                let byte = |at: usize| {
                    let at = first * 2 + at;
                    u32::from(row[(at / 2) & (WIDTH - 1)] >> (8 * (at & 1)) & 0xFF)
                };
                for (x, pixel) in line.iter_mut().enumerate() {
                    *pixel = byte(3 * x) << 16 | byte(3 * x + 1) << 8 | byte(3 * x + 2);
                }
            } else {
                for (x, pixel) in line.iter_mut().enumerate() {
                    *pixel = widen(row[(first + x) & (WIDTH - 1)]);
                }
            }
        }
        view
    }
}
