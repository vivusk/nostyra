//! The backgrounds: tiles, tiles that are rotated and scaled, and bitmaps.

use crate::console::WIDTH;
use crate::ppu::{Affine, Registers};
use crate::ppu_line::{background_rank, Row};

/// Colours of a line that come from a bitmap instead of the palette.
pub struct Direct {
    pub is_used: bool,
    pub colors: [u32; WIDTH],
}

impl Default for Direct {
    fn default() -> Self {
        Self {
            is_used: false,
            colors: [0; WIDTH],
        }
    }
}

/// Four pixels of four bits to four of sixteen bits, with `attributes` on all that are not
/// transparent.
#[inline(always)]
fn widen(pixels: u32, attributes: u16) -> [u16; 4] {
    let mut wide = u64::from(pixels & 0xFFFF);
    wide = (wide | wide << 24) & 0x0000_00FF_0000_00FF;
    wide = (wide | wide << 12) & 0x000F_000F_000F_000F;
    let opaque = (wide + 0x000F_000F_000F_000F) >> 4 & 0x0001_0001_0001_0001;
    let result = wide | (opaque * u64::from(attributes));
    [0, 16, 32, 48].map(|at| (result >> at) as u16)
}

fn mirror(pixels: u32) -> u32 {
    let swapped = pixels.swap_bytes();
    (swapped & 0x0F0F_0F0F) << 4 | swapped >> 4 & 0x0F0F_0F0F
}

/// Repeats every so-manieth pixel over the next ones.
fn coarsen(row: &mut Row, size: usize) {
    if size > 1 {
        for group in row.chunks_mut(size) {
            group.fill(group[0]);
        }
    }
}

/// Width and height of a background's mosaic blocks.
fn mosaic(r: &Registers, control: u16) -> [usize; 2] {
    if control >> 6 & 1 == 0 {
        return [1, 1];
    }
    [r.mosaic & 15, r.mosaic >> 4 & 15].map(|size| usize::from(size) + 1)
}

pub fn draw_text(r: &Registers, vram: &[u8], index: usize, line: usize, out: &mut Row) {
    let control = r.backgrounds[index];
    let rank = background_rank(index, control & 3);
    let [across, down] = mosaic(r, control);
    let [scroll_x, scroll_y] = r.scroll[index].map(usize::from);
    let (wide, tall) = (control >> 14 & 1 != 0, control >> 15 != 0);
    let y = (line - line % down + scroll_y) & if tall { 511 } else { 255 };
    // Maps of 32 by 32 tiles, side by side and then below each other.
    let mut map = usize::from(control >> 8 & 31) * 0x800 + (y / 8 % 32) * 64;
    if y >= 256 {
        map += if wide { 0x1000 } else { 0x800 };
    }
    let tiles = usize::from(control >> 2 & 3) * 0x4000;
    let many_colors = control >> 7 & 1 != 0;
    let columns = if wide { 64 } else { 32 };
    // A tile more than fits, then cut at the right place.
    let mut row = [0u16; WIDTH + 8];
    let targets = row.as_chunks_mut::<8>().0;
    for (column, target) in targets.iter_mut().enumerate() {
        let column = (scroll_x / 8 + column) % columns;
        let entry = map + column % 32 * 2 + column / 32 * 0x800;
        let Some(&[low, high]) = vram.get(entry..entry + 2) else {
            continue;
        };
        let entry = u16::from_le_bytes([low, high]);
        let tile = usize::from(entry & 0x3FF);
        let row_in_tile = if entry >> 11 & 1 != 0 {
            7 - y % 8
        } else {
            y % 8
        };
        let mirrored = entry >> 10 & 1 != 0;
        if many_colors {
            let at = tiles + tile * 64 + row_in_tile * 8;
            let Some(pixels) = vram[..0x1_0000].get(at..at + 8) else {
                continue;
            };
            for (x, target) in target.iter_mut().enumerate() {
                let pixel = u16::from(pixels[if mirrored { 7 - x } else { x }]);
                *target = if pixel != 0 { pixel | rank } else { 0 };
            }
        } else {
            let at = tiles + tile * 32 + row_in_tile * 4;
            let Some(&[a, b, c, d]) = vram[..0x1_0000].get(at..at + 4) else {
                continue;
            };
            let mut pixels = u32::from_le_bytes([a, b, c, d]);
            if pixels == 0 {
                continue;
            }
            if mirrored {
                pixels = mirror(pixels);
            }
            let attributes = rank | entry >> 12 << 4;
            target[..4].copy_from_slice(&widen(pixels, attributes));
            target[4..].copy_from_slice(&widen(pixels >> 16, attributes));
        }
    }
    let fine = scroll_x % 8;
    out.copy_from_slice(&row[fine..fine + WIDTH]);
    coarsen(out, across);
}

/// Where the line starts in the picture, and the steps per pixel.
fn affine_line(affine: &Affine, line: usize, down: usize) -> ([i32; 2], [i32; 2]) {
    let [a, b, c, d] = affine.matrix.map(i32::from);
    // The mosaic goes back to the first line of its block.
    let back = (line % down) as i32;
    let start = [
        affine.at[0].wrapping_sub(b * back),
        affine.at[1].wrapping_sub(d * back),
    ];
    (start, [a, c])
}

pub fn draw_affine(r: &Registers, vram: &[u8], index: usize, line: usize, out: &mut Row) {
    let control = r.backgrounds[index];
    let rank = background_rank(index, control & 3);
    let [across, down] = mosaic(r, control);
    let ([mut x, mut y], [step_x, step_y]) = affine_line(&r.affine[index - 2], line, down);
    let map = usize::from(control >> 8 & 31) * 0x800;
    let tiles = usize::from(control >> 2 & 3) * 0x4000;
    let size = 128i32 << (control >> 14);
    let repeats = control >> 13 & 1 != 0;
    for target in out.iter_mut() {
        let (mut px, mut py) = (x >> 8, y >> 8);
        (x, y) = (x.wrapping_add(step_x), y.wrapping_add(step_y));
        if repeats {
            (px, py) = (px & (size - 1), py & (size - 1));
        } else if (px | py) & !(size - 1) != 0 {
            continue;
        }
        let (px, py) = (px as usize, py as usize);
        let tile = vram
            .get(map + py / 8 * (size as usize / 8) + px / 8)
            .map_or(0, |&tile| usize::from(tile));
        let at = tiles + tile * 64 + py % 8 * 8 + px % 8;
        let pixel = vram.get(at).map_or(0, |&pixel| u16::from(pixel));
        if pixel != 0 {
            *target = pixel | rank;
        }
    }
    coarsen(out, across);
}

/// BG2 in modes 3 to 5. Their pixels have an index only in mode 4.
pub fn draw_bitmap(r: &Registers, vram: &[u8], line: usize, out: &mut Row, direct: &mut Direct) {
    let control = r.backgrounds[2];
    let rank = background_rank(2, control & 3);
    let [across, down] = mosaic(r, control);
    let ([mut x, mut y], [step_x, step_y]) = affine_line(&r.affine[0], line, down);
    let mode = r.control & 7;
    let page = if r.control >> 4 & 1 != 0 && mode != 3 {
        0xA000
    } else {
        0
    };
    let (width, height) = if mode == 5 { (160, 128) } else { (240, 160) };
    direct.is_used = mode != 4;
    for (target, color) in out.iter_mut().zip(&mut direct.colors) {
        let (px, py) = (x >> 8, y >> 8);
        (x, y) = (x.wrapping_add(step_x), y.wrapping_add(step_y));
        if !(0..width).contains(&px) || !(0..height).contains(&py) {
            continue;
        }
        let place = (py * width + px) as usize;
        if mode == 4 {
            let pixel = u16::from(vram[page + place]);
            if pixel != 0 {
                *target = pixel | rank;
            }
        } else {
            let at = page + 2 * place;
            *color = crate::ppu::to_xrgb(u16::from_le_bytes([vram[at], vram[at + 1]]));
            *target = rank;
        }
    }
    coarsen(out, across);
    if across > 1 && direct.is_used {
        for group in direct.colors.chunks_mut(across) {
            group.fill(group[0]);
        }
    }
}
