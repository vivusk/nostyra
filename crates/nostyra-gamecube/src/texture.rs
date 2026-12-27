//! Textures of the console, to plain RGBA.

/// Formats by their number: block width and height, bits per texel.
fn shape(format: u32) -> (usize, usize, usize) {
    match format {
        0 | 8 => (8, 8, 4),
        1 | 2 | 9 => (8, 4, 8),
        14 => (8, 8, 4),
        6 => (4, 4, 32),
        _ => (4, 4, 16),
    }
}

/// Bytes of one level.
pub fn level_bytes(format: u32, width: usize, height: usize) -> usize {
    let (w, h, bits) = shape(format);
    width.div_ceil(w) * height.div_ceil(h) * (w * h * bits / 8)
}

pub fn has_palette(format: u32) -> bool {
    matches!(format, 8..=10)
}

fn wide(value: u32, bits: u32) -> u8 {
    match bits {
        3 => (value << 5 | value << 2 | value >> 1) as u8,
        4 => (value * 17) as u8,
        5 => (value << 3 | value >> 2) as u8,
        _ => (value << 2 | value >> 4) as u8,
    }
}

fn rgb565(v: u32) -> [u8; 4] {
    [
        wide(v >> 11 & 31, 5),
        wide(v >> 5 & 63, 6),
        wide(v & 31, 5),
        255,
    ]
}

fn rgb5a3(v: u32) -> [u8; 4] {
    if v & 0x8000 != 0 {
        [
            wide(v >> 10 & 31, 5),
            wide(v >> 5 & 31, 5),
            wide(v & 31, 5),
            255,
        ]
    } else {
        [
            wide(v >> 8 & 15, 4),
            wide(v >> 4 & 15, 4),
            wide(v & 15, 4),
            wide(v >> 12 & 7, 3),
        ]
    }
}

fn paletted(palette: &[u8], kind: u32, index: usize) -> [u8; 4] {
    let at = index * 2;
    let entry = palette
        .get(at..at + 2)
        .map_or(0, |b| u32::from(b[0]) << 8 | u32::from(b[1]));
    match kind {
        0 => {
            let i = entry as u8;
            [i, i, i, (entry >> 8) as u8]
        }
        1 => rgb565(entry),
        _ => rgb5a3(entry),
    }
}

/// One level. Data that is missing is black.
pub fn decode(
    data: &[u8],
    format: u32,
    width: usize,
    height: usize,
    palette: (&[u8], u32),
) -> Vec<u8> {
    let mut out = vec![0u8; width * height * 4];
    let (block_w, block_h, bits) = shape(format);
    let block_bytes = block_w * block_h * bits / 8;
    let mut blocks = data.chunks_exact(block_bytes);
    for by in (0..height).step_by(block_h) {
        for bx in (0..width).step_by(block_w) {
            let Some(block) = blocks.next() else {
                return out;
            };
            let mut put = |x: usize, y: usize, colour: [u8; 4]| {
                let (x, y) = (bx + x, by + y);
                if x < width && y < height {
                    let at = (y * width + x) * 4;
                    out[at..at + 4].copy_from_slice(&colour);
                }
            };
            if format == 14 {
                for (i, part) in block.as_chunks::<8>().0.iter().enumerate() {
                    compressed(part, |x, y, c| put(i % 2 * 4 + x, i / 2 * 4 + y, c));
                }
                continue;
            }
            for i in 0..block_w * block_h {
                let half = |at: usize| u32::from(block[at]) << 8 | u32::from(block[at + 1]);
                let nibble = |at: usize| u32::from(block[at / 2] >> (4 - at % 2 * 4) & 15);
                let grey = |i: u8, a: u8| [i, i, i, a];
                let colour = match format {
                    0 => {
                        let v = wide(nibble(i), 4);
                        grey(v, v)
                    }
                    1 => grey(block[i], block[i]),
                    2 => {
                        let v = u32::from(block[i]);
                        grey(wide(v & 15, 4), wide(v >> 4, 4))
                    }
                    3 => grey(block[i * 2 + 1], block[i * 2]),
                    4 => rgb565(half(i * 2)),
                    5 => rgb5a3(half(i * 2)),
                    6 => [
                        block[i * 2 + 1],
                        block[i * 2 + 32],
                        block[i * 2 + 33],
                        block[i * 2],
                    ],
                    8 => paletted(palette.0, palette.1, nibble(i) as usize),
                    9 => paletted(palette.0, palette.1, block[i] as usize),
                    10 => paletted(palette.0, palette.1, half(i * 2) as usize & 0x3FFF),
                    _ => [255, 0, 255, 255],
                };
                put(i % block_w, i / block_w, colour);
            }
        }
    }
    out
}

/// A 4x4 part of a compressed texture: two colours, and two between them.
fn compressed(part: &[u8], mut put: impl FnMut(usize, usize, [u8; 4])) {
    let first = u32::from(part[0]) << 8 | u32::from(part[1]);
    let second = u32::from(part[2]) << 8 | u32::from(part[3]);
    let (a, b) = (rgb565(first), rgb565(second));
    let mix = |wa: u32, wb: u32, shift: u32| {
        let mut colour = [255u8; 4];
        for i in 0..3 {
            colour[i] = ((u32::from(a[i]) * wa + u32::from(b[i]) * wb) >> shift) as u8;
        }
        colour
    };
    let colours = if first > second {
        [a, b, mix(5, 3, 3), mix(3, 5, 3)]
    } else {
        let mut clear = mix(1, 1, 1);
        clear[3] = 0;
        [a, b, mix(1, 1, 1), clear]
    };
    for y in 0..4 {
        for x in 0..4 {
            put(x, y, colours[(part[4 + y] >> (6 - 2 * x) & 3) as usize]);
        }
    }
}
