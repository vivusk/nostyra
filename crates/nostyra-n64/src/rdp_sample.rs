//! Reads textures for a batch of pixels.

use crate::rdp_pixel::{each, Eight, Wide, BLOCKS};
use crate::rdp_texture::{Axis, Textures};

/// Where the texels around a point are, along one axis.
struct Place {
    first: Eight,
    second: Eight,
    /// The way from the first to the second, in 32nds.
    between: Eight,
}

#[inline(always)]
fn wrap(value: Eight, axis: &Axis) -> Eight {
    if axis.mask == 0 {
        return value;
    }
    let mask = (1 << axis.mask) - 1;
    if axis.mirror {
        // Every second copy runs backwards.
        each(|i| (value[i] ^ -(value[i] >> axis.mask & 1)) & mask)
    } else {
        each(|i| value[i] & mask)
    }
}

#[inline(always)]
fn place(coordinate: &Eight, axis: &Axis) -> Place {
    let shifted = if axis.shift <= 10 {
        each(|i| coordinate[i] >> axis.shift)
    } else {
        each(|i| i32::from((coordinate[i] << (16 - axis.shift)) as i16))
    };
    let mut value = each(|i| shifted[i] - (axis.low << 3));
    if axis.is_clamped() {
        let last = axis.last() << 5;
        let end = (axis.high - axis.low) << 3;
        value = each(|i| {
            let inside = if value[i] >= end { last } else { value[i] };
            inside.max(0)
        });
    }
    let whole = each(|i| value[i] >> 5);
    Place {
        first: wrap(whole, axis),
        second: wrap(each(|i| whole[i] + 1), axis),
        between: each(|i| value[i] & 31),
    }
}

/// Fills `out` with the colours of a tile at the given places.
#[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
pub fn sample(
    textures: &mut Textures,
    index: usize,
    bilinear: bool,
    (s, t): (&Wide, &Wide),
    count: usize,
    out: &mut [Wide; 4],
) {
    let tile = textures.tiles[index];
    let blocks = count.div_ceil(8);
    let mut nearest = [[0u32; 8]; BLOCKS];
    let mut across = [[0u32; 8]; BLOCKS];
    let mut down = [[0u32; 8]; BLOCKS];
    let mut weights = [([0; 8], [0; 8]); BLOCKS];

    let is_small = textures.decoded(index).is_some();
    let textures = &*textures;
    let decoded = textures.last_decoded(index);
    let width = decoded.width as i32;
    let (last_s, last_t) = (width - 1, decoded.height as i32 - 1);
    for b in 0..blocks {
        let s = place(&s[b], &tile.s);
        let t = place(&t[b], &tile.t);
        if !is_small {
            let read = |s: &Eight, t: &Eight| {
                std::array::from_fn(|i| textures.single(index, s[i] as usize, t[i] as usize))
            };
            nearest[b] = read(&s.first, &t.first);
            if bilinear {
                across[b] = read(&s.second, &t.first);
                down[b] = read(&s.first, &t.second);
                weights[b] = weigh(&s.between, &t.between);
                let corner = read(&s.second, &t.second);
                for i in 0..8 {
                    if s.between[i] + t.between[i] >= 32 {
                        nearest[b][i] = corner[i];
                        std::mem::swap(&mut across[b][i], &mut down[b][i]);
                    }
                }
            }
            continue;
        }
        let read = |s: &Eight, t: &Eight| -> [u32; 8] {
            let at = each(|i| t[i].min(last_t) * width + s[i].min(last_s));
            std::array::from_fn(|i| decoded.texels.get(at[i] as usize).copied().unwrap_or(0))
        };
        if !bilinear {
            nearest[b] = read(&s.first, &t.first);
            continue;
        }
        // The hardware looks at three of the four texels only: those of the triangle that
        // the point lies in.
        let upper = each(|i| -i32::from(s.between[i] + t.between[i] >= 32));
        let pick = |a: &Eight, b: &Eight| each(|i| a[i] & !upper[i] | b[i] & upper[i]);
        let (near_s, far_s) = (pick(&s.first, &s.second), pick(&s.second, &s.first));
        let (near_t, far_t) = (pick(&t.first, &t.second), pick(&t.second, &t.first));
        nearest[b] = read(&near_s, &near_t);
        across[b] = read(&far_s, &near_t);
        down[b] = read(&near_s, &far_t);
        weights[b] = weigh(&s.between, &t.between);
    }

    for b in 0..blocks {
        let texels = if bilinear {
            let (a, d) = &weights[b];
            // Two channels in one number: each needs 13 bits on the way.
            let mix = |shift: u32| -> [u32; 8] {
                std::array::from_fn(|i| {
                    let part = |texel: u32| texel >> shift & 0x00FF_00FF;
                    let rest = 32 - a[i] - d[i];
                    let sum = part(nearest[b][i]) * rest
                        + part(across[b][i]) * a[i]
                        + part(down[b][i]) * d[i]
                        + 0x0010_0010;
                    sum >> 5 & 0x00FF_00FF
                })
            };
            let (even, odd) = (mix(0), mix(8));
            std::array::from_fn(|i| even[i] | odd[i] << 8)
        } else {
            nearest[b]
        };
        for (channel, out) in out.iter_mut().enumerate() {
            out[b] = each(|i| (texels[i] >> (8 * channel) & 0xFF) as i32);
        }
    }
}

/// Turns YUV, which comes as U, V, Y and Y, into colours. The combiner finishes the job.
#[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
pub fn convert(texture: &mut [Wide; 4], factors: &[i32; 4], is_yuv: bool, blocks: usize) {
    // The factors are in the middle between two of the numbers that the command can hold.
    let k = factors.map(|k| 2 * k + 1);
    let [red, green, blue, alpha] = texture;
    for b in 0..blocks {
        let (mut u, mut v, y) = (red[b], green[b], blue[b]);
        if is_yuv {
            (u, v) = (each(|i| u[i] - 128), each(|i| v[i] - 128));
        }
        red[b] = each(|i| y[i] + ((k[0] * v[i] + 0x80) >> 8));
        green[b] = each(|i| y[i] + ((k[1] * u[i] + k[2] * v[i] + 0x80) >> 8));
        blue[b] = each(|i| y[i] + ((k[3] * u[i] + 0x80) >> 8));
        alpha[b] = y;
    }
}

/// How much the neighbours along s and t count.
#[inline(always)]
fn weigh(s: &Eight, t: &Eight) -> ([u32; 8], [u32; 8]) {
    let flip = each(|i| -i32::from(s[i] + t[i] >= 32));
    let weight = |value: &Eight| -> [u32; 8] {
        std::array::from_fn(|i| ((32 - value[i]) & flip[i] | value[i] & !flip[i]) as u32)
    };
    (weight(s), weight(t))
}
