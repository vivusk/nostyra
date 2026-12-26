//! Where a picture and its depths are in video memory, and the way of its rows from there and
//! back.

use std::ops::Range;

use crate::geometry::BAND;
use crate::paint::Band;
use crate::texture::unpack;
use crate::vram::{pages_around, Pages, PAGE, VRAM};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Target {
    pub place: usize,
    /// Dots from one row to the next.
    pub stride: usize,
    pub format: u32,
    pub depth_place: usize,
    pub depth_stride: usize,
}

/// A colour in the format of a picture.
#[inline(always)]
pub fn pack(color: u32, format: u32) -> u32 {
    match format {
        0 => color >> 3 & 0x1F | color >> 5 & 0x7E0 | color >> 8 & 0xF800,
        1 => color >> 3 & 0x1F | color >> 6 & 0x3E0 | color >> 9 & 0x7C00 | color >> 16 & 0x8000,
        2 => color >> 4 & 0xF | color >> 8 & 0xF0 | color >> 12 & 0xF00 | color >> 16 & 0xF000,
        _ => color,
    }
}

impl Target {
    fn dot(&self) -> usize {
        if self.format == 3 {
            4
        } else {
            2
        }
    }

    /// Bytes that rows of the picture take.
    pub fn color_bytes(&self, rows: Range<usize>, wide: usize) -> Range<usize> {
        let line = self.stride * self.dot();
        let start = self.place + rows.start * line;
        start..start + rows.len().saturating_sub(1) * line + wide * self.dot()
    }

    pub fn depth_bytes(&self, rows: Range<usize>, wide: usize) -> Range<usize> {
        let line = self.depth_stride * 2;
        let start = self.depth_place + rows.start * line;
        start..start + rows.len().saturating_sub(1) * line + wide * 2
    }

    /// Whether no two dots share their bytes. If some do, the order of rows matters.
    pub fn is_simple(&self, rows: usize, wide: usize, has_depth: bool) -> bool {
        let color = self.color_bytes(0..rows, wide);
        let depth = self.depth_bytes(0..rows, wide);
        let fits = |bytes: &Range<usize>| bytes.end <= VRAM;
        self.stride >= wide
            && fits(&color)
            && (!has_depth
                || self.depth_stride >= wide
                    && fits(&depth)
                    && (color.end <= depth.start || depth.end <= color.start))
    }
}

/// Goes through a piece of video memory, page by page: first a place in the row, then the
/// words. Rows begin at even places, and formats with 16 bits have two dots in a word.
fn halves(pages: &Pages, place: usize, count: usize, mut what: impl FnMut(usize, &mut u32, u32)) {
    let mut done = 0;
    while done < count {
        let at = (place + done * 2) % VRAM;
        let now = (count - done).min((PAGE - at % PAGE).div_ceil(2));
        let mut page = pages.page(at / PAGE);
        for i in 0..now {
            let at = at % PAGE + i * 2;
            what(
                done + i,
                &mut page[at / 4 % (PAGE / 4)],
                at as u32 / 2 % 2 * 16,
            );
        }
        done += now;
    }
}

fn load_words(pages: &Pages, place: usize, into: &mut [u32]) {
    let (mut place, mut into) = (place, into);
    while !into.is_empty() {
        let first = place % VRAM % PAGE / 4;
        let count = into.len().min(PAGE / 4 - first);
        let (now, later) = into.split_at_mut(count);
        now.copy_from_slice(&pages.page(place % VRAM / PAGE)[first..first + count]);
        into = later;
        place += count * 4;
    }
}

fn store_words(pages: &Pages, place: usize, from: &[u32]) {
    let (mut place, mut from) = (place, from);
    while !from.is_empty() {
        let first = place % VRAM % PAGE / 4;
        let count = from.len().min(PAGE / 4 - first);
        let (now, later) = from.split_at(count);
        pages.page(place % VRAM / PAGE)[first..first + count].copy_from_slice(now);
        from = later;
        place += count * 4;
    }
}

impl Target {
    /// Gets a row of colours.
    pub fn load_row(&self, pages: &Pages, row: usize, into: &mut [u32]) {
        let place = self.place + row * self.stride * self.dot();
        if self.format == 3 {
            load_words(pages, place, into);
        } else {
            halves(pages, place, into.len(), |i, word, shift| {
                let color = unpack(*word >> shift & 0xFFFF, self.format);
                // There is no stencil without a bit for it.
                into[i] = if self.format == 0 {
                    color & 0xFF_FFFF
                } else {
                    color
                };
            });
        }
    }

    fn rows(&self, band: &Band, rows: usize) -> impl Iterator<Item = (usize, Range<usize>)> {
        let (first, wide) = (band.first_row, band.wide);
        let last = rows.min(first + BAND);
        (first..last).map(move |row| (row, (row - first) * wide..(row - first + 1) * wide))
    }

    pub fn load(&self, pages: &Pages, band: &mut Band, rows: usize, wide: usize, has_depth: bool) {
        for (row, dots) in self.rows(band, rows) {
            let start = dots.start;
            self.load_row(pages, row, &mut band.colors[start..start + wide]);
            if has_depth {
                let place = self.depth_place + row * self.depth_stride * 2;
                let depths = &mut band.depths[start..start + wide];
                halves(pages, place, wide, |i, word, shift| {
                    depths[i] = (*word >> shift) as u16;
                });
            }
        }
    }

    pub fn store(&self, pages: &Pages, band: &Band, rows: usize, wide: usize, has_depth: bool) {
        let put = |word: &mut u32, shift: u32, value: u32| {
            *word = *word & !(0xFFFF << shift) | value << shift;
        };
        for (row, dots) in self.rows(band, rows) {
            let start = dots.start;
            let colors = &band.colors[start..start + wide];
            let place = self.place + row * self.stride * self.dot();
            if self.format == 3 {
                store_words(pages, place, colors);
            } else {
                halves(pages, place, wide, |i, word, shift| {
                    put(word, shift, pack(colors[i], self.format));
                });
            }
            if has_depth {
                let place = self.depth_place + row * self.depth_stride * 2;
                let depths = &band.depths[start..start + wide];
                halves(pages, place, wide, |i, word, shift| {
                    put(word, shift, depths[i].into());
                });
            }
        }
    }
}

/// The pages of some bytes. Video memory begins again at its end.
pub fn pages(bytes: &Range<usize>) -> [Range<usize>; 2] {
    pages_around(bytes.start, bytes.len())
}
