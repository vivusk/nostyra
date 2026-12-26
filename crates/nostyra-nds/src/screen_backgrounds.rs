//! Lines of the 2D backgrounds. A pixel is a colour of 15 bits; bit 15 says that there is one.

use crate::screen::{Screen, View};
use crate::video::WIDTH;

/// A line, with room for the tile that is cut off on the left and the one on the right.
pub const ROOM: usize = WIDTH + 16;
pub type Pixels = [u16; ROOM];

const THERE: u16 = 0x8000;

/// Kinds of background with a matrix.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Turned {
    /// Tiles with 8 bits in the map.
    Small,
    /// With 16 bits.
    Large,
    Palette,
    Direct,
    /// One picture in all of the video memory.
    Huge,
}

/// Draws a line. Gives the first pixel's place, or `None` if there is nothing to see.
pub fn draw(
    screen: &Screen,
    view: &View<'_>,
    index: usize,
    mode: u32,
    line: usize,
    pixels: &mut Pixels,
) -> Option<usize> {
    let control = screen.background(index);
    let has_mosaic = control >> 6 & 1 != 0;
    let [width, height] = if has_mosaic {
        screen.mosaic(false)
    } else {
        [1, 1]
    };
    let extended = |control: u32| match (control >> 7 & 1, control >> 2 & 1) {
        (0, _) => Turned::Large,
        (_, 0) => Turned::Palette,
        _ => Turned::Direct,
    };
    let turned = match (mode, index) {
        (6, 2) if view.unit == 0 => Some(Turned::Huge),
        (6 | 7, _) => return None,
        (_, 0 | 1) => None,
        (1 | 2, 3) | (2 | 4, 2) => Some(Turned::Small),
        (3..=5, 3) | (5, 2) => Some(extended(control)),
        _ => None,
    };
    let above = line % height;
    let first = match turned {
        None => text(screen, view, index, line - above, pixels)?,
        Some(kind) => {
            let [_, dx, _, dy] = screen.matrix(index & 1);
            let [x, y] = screen.origin(index & 1);
            let above = above as i32;
            let origin = [x - dx.wrapping_mul(above), y - dy.wrapping_mul(above)];
            turn(screen, view, index, kind, origin, pixels);
            0
        }
    };
    if width > 1 {
        for block in pixels[first..first + WIDTH].chunks_mut(width) {
            let color = block[0];
            block.fill(color);
        }
    }
    Some(first)
}

/// Where the units find tiles and maps of their 2D tiles.
fn bases(screen: &Screen, view: &View<'_>, control: u32) -> [u32; 2] {
    let more = if view.unit == 0 { screen.control() } else { 0 };
    let tiles = (control >> 2 & 15) * 0x4000 + (more >> 24 & 7) * 0x1_0000;
    let map = (control >> 8 & 31) * 0x800 + (more >> 27 & 7) * 0x1_0000;
    [tiles, map]
}

#[inline(always)]
fn paint(target: &mut [u16; 8], colors: &[[u8; 2]; 256], indices: [u8; 8]) {
    for (pixel, index) in target.iter_mut().zip(indices) {
        let color = u16::from_le_bytes(colors[usize::from(index)]) | THERE;
        *pixel = if index == 0 { 0 } else { color };
    }
}

/// The eight pixels of a row with 4 bits each, one per byte.
#[inline(always)]
pub fn spread(row: u32) -> u64 {
    let row = u64::from(row);
    let row = (row | row << 16) & 0x0000_FFFF_0000_FFFF;
    let row = (row | row << 8) & 0x00FF_00FF_00FF_00FF;
    (row | row << 4) & 0x0F0F_0F0F_0F0F_0F0F
}

fn text(
    screen: &Screen,
    view: &View<'_>,
    index: usize,
    line: usize,
    pixels: &mut Pixels,
) -> Option<usize> {
    let control = screen.background(index);
    let [scroll, down] = screen.scroll(index);
    let y = down + line as u32;
    let [tiles, mut map] = bases(screen, view, control);
    let is_wide = control >> 14 & 1 != 0;
    if control >> 15 & 1 != 0 && y & 0x100 != 0 {
        map += if is_wide { 0x1000 } else { 0x800 };
    }
    map += (y & 0xF8) << 3;
    let right = map + if is_wide { 0x800 } else { 0 };
    let halves = [map, right].map(|address| view.background(address));

    let has_256 = control >> 7 & 1 != 0;
    let has_sets = has_256 && screen.control() >> 30 & 1 != 0;
    let colors = if has_sets {
        let slot = if index < 2 && control >> 13 & 1 != 0 {
            index + 2
        } else {
            index
        };
        view.large_palettes(slot)
    } else {
        view.palette(false)
    };

    let mut seen = 0;
    let mut last = (u32::MAX, [0u16; 8]);
    for (column, target) in pixels
        .as_chunks_mut::<8>()
        .0
        .iter_mut()
        .enumerate()
        .take(33)
    {
        let column = (scroll >> 3) as usize + column;
        let entry = view
            .memory
            .half(halves[column >> 5 & 1] + 2 * (column & 31));
        let entry = u32::from(entry);
        // Equal neighbours are frequent: empty and plain areas.
        if entry == last.0 {
            *target = last.1;
            continue;
        }
        let row = if entry >> 11 & 1 != 0 { !y & 7 } else { y & 7 };
        let tile = entry & 0x3FF;
        let (bits, palette) = if has_256 {
            let place = view.background(tiles + 64 * tile + 8 * row);
            let set = if has_sets { entry >> 12 } else { 0 };
            let row = u64::from_le_bytes(view.memory.get(place));
            (row, colors + 0x200 * set as usize)
        } else {
            let place = view.background(tiles + 32 * tile + 4 * row);
            let row = spread(view.memory.word(place));
            (row, colors + 0x20 * (entry >> 12) as usize)
        };
        seen |= bits;
        if bits == 0 {
            *target = [0; 8];
        } else {
            let indices = if entry >> 10 & 1 != 0 {
                bits.to_be_bytes()
            } else {
                bits.to_le_bytes()
            };
            paint(target, view.colors(palette), indices);
        }
        last = (entry, *target);
    }
    (seen != 0).then_some(scroll as usize & 7)
}

struct Area {
    width: u32,
    height: u32,
    repeats: bool,
}

/// Goes along a line of a turned background; `sample` knows the colour at a point.
#[inline(always)]
fn walk(
    pixels: &mut Pixels,
    [mut x, mut y]: [i32; 2],
    [step_x, step_y]: [i32; 2],
    area: &Area,
    sample: impl Fn(u32, u32) -> u16,
) {
    let (across, down) = (area.width - 1, area.height - 1);
    for pixel in &mut pixels[..WIDTH] {
        let (at_x, at_y) = ((x >> 8) as u32, (y >> 8) as u32);
        let is_inside = area.repeats || at_x <= across && at_y <= down;
        *pixel = if is_inside {
            sample(at_x & across, at_y & down)
        } else {
            0
        };
        x = x.wrapping_add(step_x);
        y = y.wrapping_add(step_y);
    }
}

fn turn(
    screen: &Screen,
    view: &View<'_>,
    index: usize,
    kind: Turned,
    origin: [i32; 2],
    pixels: &mut Pixels,
) {
    let control = screen.background(index);
    let size = control >> 14 & 3;
    let [step_x, _, step_y, _] = screen.matrix(index & 1);
    let steps = [step_x, step_y];
    let (width, height) = match kind {
        Turned::Small | Turned::Large => (128 << size, 128 << size),
        Turned::Huge if size & 1 != 0 => (1024, 512),
        Turned::Huge => (512, 1024),
        _ => [(128, 128), (256, 256), (512, 256), (512, 512)][size as usize],
    };
    let area = Area {
        width,
        height,
        repeats: control >> 13 & 1 != 0,
    };
    let [tiles, map] = bases(screen, view, control);
    let picture = if kind == Turned::Huge {
        0
    } else {
        (control >> 8 & 31) * 0x4000
    };
    let memory = view.memory;
    let colors: &[[u8; 2]; 256] = view.colors(view.palette(false));
    let color = |index: u8| match index {
        0 => 0,
        index => u16::from_le_bytes(colors[usize::from(index)]) | THERE,
    };
    let byte = |address: u32| memory.get::<1>(view.background(address))[0];
    match kind {
        Turned::Small => walk(pixels, origin, steps, &area, |x, y| {
            let tile = u32::from(byte(map + (y >> 3) * (width >> 3) + (x >> 3)));
            color(byte(tiles + 64 * tile + 8 * (y & 7) + (x & 7)))
        }),
        Turned::Large => {
            let sets = (screen.control() >> 30 & 1 != 0).then(|| view.large_palettes(index));
            walk(pixels, origin, steps, &area, |x, y| {
                let at = map + 2 * ((y >> 3) * (width >> 3) + (x >> 3));
                let entry = u32::from(memory.half(view.background(at)));
                let x = if entry >> 10 & 1 != 0 { !x } else { x } & 7;
                let y = if entry >> 11 & 1 != 0 { !y } else { y } & 7;
                let index = byte(tiles + 64 * (entry & 0x3FF) + 8 * y + x);
                match sets {
                    Some(sets) if index != 0 => {
                        let set = sets + 0x200 * (entry >> 12) as usize;
                        memory.half(set + 2 * usize::from(index)) | THERE
                    }
                    _ => color(index),
                }
            });
        }
        // Not turned at all, as captured pictures are shown: from one row only.
        Turned::Direct | Turned::Palette | Turned::Huge if steps == [0x100, 0] => {
            let y = (origin[1] >> 8) as u32;
            if !area.repeats && y >= height {
                pixels.fill(0);
                return;
            }
            let row = (y & (height - 1)) * width;
            let origin = [origin[0], 0];
            if kind == Turned::Direct {
                let row = view.background(picture + 2 * row);
                walk(pixels, origin, steps, &area, |x, _| {
                    memory.half(row + 2 * x as usize)
                });
            } else {
                let row = view.background(picture + row);
                walk(pixels, origin, steps, &area, |x, _| {
                    color(memory.get::<1>(row + x as usize)[0])
                });
            }
        }
        Turned::Direct => walk(pixels, origin, steps, &area, |x, y| {
            memory.half(view.background(picture + 2 * (y * width + x)))
        }),
        Turned::Palette | Turned::Huge => walk(pixels, origin, steps, &area, |x, y| {
            color(byte(picture + y * width + x))
        }),
    }
}
