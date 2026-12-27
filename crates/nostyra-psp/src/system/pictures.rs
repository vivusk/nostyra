//! Pictures of films on their way to the screen. A program either gets them in colours, or as
//! levels in a place of its own, out of which it has the part in colours that it wants
//! (`sceMpegAvcCsc`).

use super::film::NOT_A_FILM;
use crate::console::Console;
use crate::h264::Picture;

/// Formats of pictures.
const FORMAT_5650: u32 = 0;
const FORMAT_5551: u32 = 1;
const FORMAT_4444: u32 = 2;
pub const FORMAT_8888: u32 = 3;

pub fn set_format(c: &mut Console) -> u32 {
    let format = c.read_word(c.a(1).wrapping_add(4));
    c.kernel.film.format = format.min(FORMAT_8888);
    0
}

/// Red, green and blue, in 1/65,536: from all 256 levels (ITU-T T.871, 7), or from levels
/// between 16 and 235, and 16 and 240 (ITU-R BT.601). The film says which (H.264, E.2.1). A
/// program of ours cannot see what the console makes of it, and PPSSPP always takes the
/// second.
pub fn colour([y, cb, cr]: [u8; 3], is_full: bool) -> [u32; 3] {
    let (y, cb, cr) = (i32::from(y), i32::from(cb) - 128, i32::from(cr) - 128);
    let (y, [red, green_blue, green_red, blue]) = if is_full {
        (y << 16, [91_881, 22_554, 46_802, 116_130])
    } else {
        ((y - 16) * 76_309, [104_597, 25_675, 53_279, 132_201])
    };
    let y = y + (1 << 15);
    let sums = [
        y + red * cr,
        y - green_blue * cb - green_red * cr,
        y + blue * cb,
    ];
    sums.map(|sum| (sum >> 16).clamp(0, 255) as u32)
}

/// The first column and row of a part of a picture, and how many it has.
type Part = [usize; 4];
pub const WHOLE: Part = [0, 0, usize::MAX, usize::MAX];

/// Writes a part of a picture to where the program wants it, `line` pixels from one row to the
/// next.
pub fn show(c: &mut Console, picture: &Picture, part: Part, to: u32, line: u32) {
    let line = line.min(1024);
    let [wide, high] = picture.size.map(|blocks| 16 * blocks);
    let format = c.kernel.film.format;
    let bytes = if format == FORMAT_8888 { 4 } else { 2 };
    let [left, top, columns, rows] = part;
    let shown = wide.saturating_sub(left).min(columns).min(line as usize);
    let rows = high.saturating_sub(top).min(rows);
    let mut row = Vec::with_capacity(4 * shown);
    let [luma, blue, red] = &picture.planes;
    for y in 0..rows {
        row.clear();
        let from = top + y;
        for x in left..left + shown {
            let at = from / 2 * (wide / 2) + x / 2;
            let levels = [luma[from * wide + x], blue[at], red[at]];
            let [r, g, b] = colour(levels, picture.is_full);
            let pixel = match format {
                FORMAT_5650 => r >> 3 | g >> 2 << 5 | b >> 3 << 11,
                FORMAT_5551 => r >> 3 | g >> 3 << 5 | b >> 3 << 10,
                FORMAT_4444 => r >> 4 | g >> 4 << 4 | b >> 4 << 8,
                _ => r | g << 8 | b << 16,
            };
            row.extend_from_slice(&pixel.to_le_bytes()[..bytes]);
        }
        c.write_bytes(to.wrapping_add(y as u32 * line * bytes as u32), &row);
    }
}

// A place for levels has a head and then the three planes, one behind the other. Size and head
// are as in PPSSPP. There, the planes are in eight pieces, which programs do not look at.

const HEAD: u32 = 128;
/// Where the head says that levels go from 0 to 255: nothing is there in PPSSPP.
const IS_FULL: u32 = 8;
/// Pictures of films are not larger than the screen.
const MOST: [u32; 2] = [480, 272];

/// The bytes of the brightness, if there can be pictures of this kind and size.
fn size(kind: u32, wide: u32, high: u32) -> Option<u32> {
    let fits = |size: u32, most: u32| size != 0 && size <= most && size.is_multiple_of(16);
    let is_known = matches!(kind, 1 | 2) && fits(wide, MOST[0]) && fits(high, MOST[1]);
    is_known.then_some(wide * high)
}

/// How large a place has to be.
pub fn levels_size(c: &mut Console) -> u32 {
    let [kind, wide, high, to] = [1, 2, 3, 4].map(|i| c.a(i));
    let Some(pixels) = size(kind, wide, high) else {
        return NOT_A_FILM;
    };
    // The second kind has its levels somewhere else.
    let levels = if kind == 1 { pixels + pixels / 2 } else { 0 };
    c.write_word(to, HEAD + levels);
    0
}

pub fn start_levels(c: &mut Console) -> u32 {
    let [kind, wide, high, to] = [1, 2, 3, 4].map(|i| c.a(i));
    if size(kind, wide, high).is_none() {
        return NOT_A_FILM;
    }
    c.write_bytes(to, &[0; HEAD as usize]);
    c.write_word(to, high / 16);
    c.write_word(to.wrapping_add(4), wide / 16);
    0
}

/// Puts a picture into its place, if it is as large as the program has said.
pub fn keep_levels(c: &mut Console, picture: &Picture, to: u32) {
    let size = [4, 0].map(|at| c.read_word(to.wrapping_add(at)) as usize);
    if picture.size != size {
        return;
    }
    c.write_word(to.wrapping_add(IS_FULL), picture.is_full.into());
    c.write_bytes(to.wrapping_add(HEAD), &picture.planes.concat());
}

/// Colours for a part of a picture out of its place.
pub fn convert(c: &mut Console) -> u32 {
    let [from, part, line, to] = [1, 2, 3, 4].map(|i| c.a(i));
    let part = [0, 4, 8, 12].map(|at| c.read_word(part.wrapping_add(at)));
    if from == 0
        || to == 0
        || part
            .iter()
            .any(|&at| !at.is_multiple_of(16) || at as i32 <= -1)
    {
        return NOT_A_FILM;
    }
    let [high, wide, is_full] = [0, 4, IS_FULL].map(|at| c.read_word(from.wrapping_add(at)));
    let Some(pixels) = wide
        .checked_mul(16)
        .zip(high.checked_mul(16))
        .and_then(|(wide, high)| size(1, wide, high))
    else {
        return NOT_A_FILM;
    };
    let pixels = pixels as usize;
    let levels = c.read_bytes(from.wrapping_add(HEAD), pixels + pixels / 2);
    let (luma, others) = levels.split_at(pixels);
    let (blue, red) = others.split_at(pixels / 4);
    let mut picture = Picture::default();
    picture.size = [wide, high].map(|blocks| blocks as usize);
    picture.is_full = is_full != 0;
    picture.planes = [luma, blue, red].map(<[u8]>::to_vec);
    show(c, &picture, part.map(|at| at as usize), to, line);
    // An estimate, too.
    c.spend(4 * pixels as u32);
    0
}
