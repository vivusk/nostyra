//! The backgrounds: tiles, tiles that are rotated and scaled, and bitmaps.

use crate::console::WIDTH;
use crate::ppu::{Affine, Registers};
use crate::ppu_line::{spread, Row, Uses, BANKS, BLOCK_BITS};

/// Background tiles lie in the first 64 KiB.
const TILES: usize = 0x1_0000;

/// Four pixels of four bits to four of sixteen bits, with `attributes` on all that are not
/// transparent.
#[inline(always)]
pub fn widen(pixels: u32, attributes: u16) -> [u16; 4] {
    let mut wide = u64::from(pixels & 0xFFFF);
    wide = (wide | wide << 24) & 0x0000_00FF_0000_00FF;
    wide = (wide | wide << 12) & 0x000F_000F_000F_000F;
    let opaque = (wide + 0x000F_000F_000F_000F) >> 4 & 0x0001_0001_0001_0001;
    let result = wide | (opaque * u64::from(attributes));
    [0, 16, 32, 48].map(|at| (result >> at) as u16)
}

/// Mirrors a row of eight pixels of four bits.
#[inline(always)]
pub fn mirror(pixels: u32) -> u32 {
    let swapped = pixels.swap_bytes();
    (swapped & 0x0F0F_0F0F) << 4 | swapped >> 4 & 0x0F0F_0F0F
}

/// The blocks from one address to another one.
fn blocks(first: usize, last: usize) -> Uses {
    let [first, last] = [first, last].map(|at| at >> BLOCK_BITS);
    (2 << last) - (1 << first)
}

const BACKGROUND_COLORS: Uses = 0xFFFF << BANKS;

/// Repeats the first pixel of each group over the others.
fn coarsen<T: Copy>(row: &mut [T; WIDTH], size: usize) {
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

#[inline(never)]
pub fn draw_text(
    r: &Registers,
    vram: &[u8],
    index: usize,
    line: usize,
    attributes: u16,
    out: &mut Row,
    uses: &mut Uses,
) {
    let Some(vram) = vram.first_chunk::<TILES>() else {
        return;
    };
    let control = r.backgrounds[index];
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
    let mut used = 0;
    if many_colors {
        used |= BACKGROUND_COLORS;
    }
    // A tile more than fits, then cut at the right place.
    let mut row = [0u16; WIDTH + 8];
    let mut column = scroll_x / 8;
    for target in row.as_chunks_mut::<8>().0 {
        let at = map + column % 32 * 2 + (column % columns) / 32 * 0x800;
        column += 1;
        if at >= TILES {
            // The map goes on where only sprites have memory.
            continue;
        }
        used |= 1 << (at >> BLOCK_BITS);
        let entry = u16::from_le_bytes([vram[at], vram[at | 1]]);
        let tile = usize::from(entry & 0x3FF);
        let row_in_tile = y % 8 ^ if entry >> 11 & 1 != 0 { 7 } else { 0 };
        let mirrored = entry >> 10 & 1 != 0;
        if many_colors {
            let at = tiles + tile * 64 + row_in_tile * 8;
            if at >= TILES {
                continue;
            }
            used |= 1 << (at >> BLOCK_BITS);
            for (x, target) in target.iter_mut().enumerate() {
                let x = if mirrored { 7 - x } else { x };
                let pixel = u16::from(vram[at + x]);
                *target = if pixel != 0 { pixel | attributes } else { 0 };
            }
        } else {
            let at = tiles + tile * 32 + row_in_tile * 4;
            if at >= TILES {
                continue;
            }
            used |= 1 << (at >> BLOCK_BITS);
            let mut pixels =
                u32::from_le_bytes([vram[at], vram[at | 1], vram[at | 2], vram[at | 3]]);
            if pixels == 0 {
                continue;
            }
            used |= 1 << (BANKS + u32::from(entry >> 12));
            if mirrored {
                pixels = mirror(pixels);
            }
            let attributes = attributes | entry >> 12 << 4;
            target[..4].copy_from_slice(&widen(pixels, attributes));
            target[4..].copy_from_slice(&widen(pixels >> 16, attributes));
        }
    }
    *uses |= used;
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

#[inline(never)]
pub fn draw_affine(
    r: &Registers,
    vram: &[u8],
    index: usize,
    line: usize,
    attributes: u16,
    out: &mut Row,
    uses: &mut Uses,
) {
    let Some(vram) = vram.first_chunk::<TILES>() else {
        return;
    };
    let control = r.backgrounds[index];
    let [across, down] = mosaic(r, control);
    let ([mut x, mut y], [step_x, step_y]) = affine_line(&r.affine[index - 2], line, down);
    let map = usize::from(control >> 8 & 31) * 0x800;
    let tiles = usize::from(control >> 2 & 3) * 0x4000;
    let size_bits = 7 + u32::from(control >> 14);
    let last = (1i32 << size_bits) - 1;
    let repeats = control >> 13 & 1 != 0;
    let map_size = 1usize << (2 * (size_bits - 3));
    *uses |= BACKGROUND_COLORS
        | blocks(map, (map + map_size - 1).min(TILES - 1))
        | blocks(tiles, tiles + 0x3FFF);
    for target in out.iter_mut() {
        let (mut px, mut py) = (x >> 8, y >> 8);
        (x, y) = (x.wrapping_add(step_x), y.wrapping_add(step_y));
        if repeats {
            (px, py) = (px & last, py & last);
        } else if (px | py) & !last != 0 {
            continue;
        }
        let (px, py) = (px as usize, py as usize);
        let place = map + (py >> 3 << (size_bits - 3)) + (px >> 3);
        if place >= TILES {
            continue;
        }
        let tile = usize::from(vram[place]);
        let at = tiles + tile * 64 + (py & 7) * 8 + (px & 7);
        let pixel = u16::from(vram[at & (TILES - 1)]);
        *target = if pixel != 0 { pixel | attributes } else { 0 };
    }
    coarsen(out, across);
}

/// BG2 in modes 3 to 5. Only the pixels of mode 4 have a place in the palette; for the other
/// two the result is a row of colours.
#[inline(never)]
pub fn draw_bitmap(
    r: &Registers,
    vram: &[u8],
    line: usize,
    attributes: u16,
    out: &mut Row,
    uses: &mut Uses,
) -> Option<[u32; WIDTH]> {
    let control = r.backgrounds[2];
    let [across, down] = mosaic(r, control);
    let ([mut x, mut y], [step_x, step_y]) = affine_line(&r.affine[0], line, down);
    let mode = r.control & 7;
    let page = if r.control >> 4 & 1 != 0 && mode != 3 {
        0xA000
    } else {
        0
    };
    let (width, height) = if mode == 5 { (160, 128) } else { (240, 160) };
    let bytes = if mode == 4 { 1 } else { 2 };
    let place = |px: i32, py: i32| page + (py * width + px) as usize * bytes;
    if step_y != 0 {
        *uses |= blocks(page, place(width - 1, height - 1));
    } else if (0..height).contains(&(y >> 8)) {
        *uses |= blocks(place(0, y >> 8), place(width - 1, y >> 8));
    }
    if mode == 4 {
        *uses |= BACKGROUND_COLORS;
        for target in out.iter_mut() {
            let (px, py) = (x >> 8, y >> 8);
            (x, y) = (x.wrapping_add(step_x), y.wrapping_add(step_y));
            if (0..width).contains(&px) && (0..height).contains(&py) {
                let pixel = u16::from(vram[place(px, py)]);
                *target = if pixel != 0 { pixel | attributes } else { 0 };
            }
        }
        coarsen(out, across);
        return None;
    }
    let mut colors = [0; WIDTH];
    for (target, color) in out.iter_mut().zip(&mut colors) {
        let (px, py) = (x >> 8, y >> 8);
        (x, y) = (x.wrapping_add(step_x), y.wrapping_add(step_y));
        if (0..width).contains(&px) && (0..height).contains(&py) {
            let at = place(px, py);
            *color = spread(u16::from_le_bytes([vram[at], vram[at + 1]]));
            *target = attributes;
        }
    }
    coarsen(out, across);
    coarsen(&mut colors, across);
    Some(colors)
}
