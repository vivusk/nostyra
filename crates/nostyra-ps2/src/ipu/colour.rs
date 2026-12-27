//! From brightness and two differences to red, green and blue, and to fewer colours.

/// A macroblock: 16 by 16 samples of brightness, then 8 by 8 of blue and of red.
pub const SAMPLES: usize = 384;
pub const PIXELS: usize = 256;

/// Colours after ITU-R BT.601 in 1/128: 1.164, 1.596, 0.813, 0.391 and 2.018.
const LIGHT: i32 = 149;
const RED_RED: i32 = 204;
const GREEN_RED: i32 = -104;
const GREEN_BLUE: i32 = -50;
const BLUE_BLUE: i32 = 258;

/// Colours below the first limit are see-through, below the second half so.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Limits(pub u16, pub u16);

/// Four bytes for each pixel, red first.
pub fn colours(samples: &[u8; SAMPLES], limits: Limits) -> [[u8; 4]; PIXELS] {
    let mut out = [[0; 4]; PIXELS];
    for y in 0..16 {
        for x in 0..16 {
            let chroma = y / 2 * 8 + x / 2;
            let blue = i32::from(samples[256 + chroma]) - 128;
            let red = i32::from(samples[320 + chroma]) - 128;
            let light = (i32::from(samples[y * 16 + x]) - 16) * LIGHT + 64;
            let level = |value: i32| (value >> 7).clamp(0, 255) as u8;
            let pixel = [
                level(light + red * RED_RED),
                level(light + red * GREEN_RED + blue * GREEN_BLUE),
                level(light + blue * BLUE_BLUE),
            ];
            let below = |limit: u16| pixel.iter().all(|part| u16::from(*part) < limit);
            let alpha = if below(limits.0) {
                0
            } else if below(limits.1) {
                0x40
            } else {
                0x80
            };
            out[y * 16 + x] = [pixel[0], pixel[1], pixel[2], alpha];
        }
    }
    out
}

/// What is added before the lower bits are cut off, by row and column.
const DITHER: [[i32; 4]; 4] = [
    [-4, 0, -3, 1],
    [2, -2, 3, -1],
    [-3, 1, -4, 0],
    [3, -1, 2, -2],
];

/// Five bits for each colour and one for being half see-through.
pub fn fewer(pixels: &[[u8; 4]; PIXELS], dither: bool) -> [u16; PIXELS] {
    std::array::from_fn(|i| {
        let [red, green, blue, alpha] = pixels[i];
        let add = if dither { DITHER[i / 16 % 4][i % 4] } else { 0 };
        let part = |value: u8| ((i32::from(value) + add).clamp(0, 255) >> 3) as u16;
        part(red) | part(green) << 5 | part(blue) << 10 | u16::from(alpha == 0x40) << 15
    })
}

/// The nearest of sixteen colours for each pixel, two in a byte.
pub fn nearest(pixels: &[u16; PIXELS], palette: &[u16; 16]) -> [u8; PIXELS / 2] {
    let parts = |colour: u16| [0, 5, 10].map(|shift| i32::from(colour >> shift & 31));
    let palette = palette.map(parts);
    let find = |colour: u16| {
        let own = parts(colour);
        let far = |other: &[i32; 3]| {
            let parts = own.iter().zip(other);
            parts.map(|(a, b)| (a - b) * (a - b)).sum::<i32>()
        };
        let best = (0..16).min_by_key(|i| far(&palette[*i]));
        best.unwrap_or(0) as u8
    };
    std::array::from_fn(|i| find(pixels[i * 2]) | find(pixels[i * 2 + 1]) << 4)
}
