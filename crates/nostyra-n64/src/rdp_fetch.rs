//! What the textures give for a batch of pixels: which tile, how it is filtered, and the
//! conversion from YUV.

use crate::rdp_lod::LARGEST;
use crate::rdp_modes::{Cycle, Modes};
use crate::rdp_pipeline::Pipeline;
use crate::rdp_pixel::{each, perspective, Batch, Eight, Primitive, Wide, BLOCKS};
use crate::rdp_sample::{average, sample, Filter, Part};

/// Nine bits, from -128 to 383: as wide as the ways to the combiner are.
#[inline(always)]
fn nine_bits(value: i32) -> i32 {
    ((value + 0x80) & 0x1FF) - 0x80
}

impl Pipeline {
    /// Fills the textures of the batch, and says how far the size is on its way to the next.
    #[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
    pub(crate) fn read_textures(&mut self, primitive: &Primitive, count: usize) {
        let batch = &mut *self.batch;
        let modes = &self.modes;
        let blocks = count.div_ceil(8);
        let two_cycles = modes.cycle == Cycle::Two;
        let needs = &self.combiner.needs[usize::from(two_cycles)];
        if modes.lod || needs.lod_fraction {
            let lowest = self.lowest_lod as i32;
            let own = [&batch.s, &batch.t, &batch.w];
            (batch.lod).find(own, blocks, modes, lowest, primitive.last_size);
        }
        if modes.perspective {
            divide(batch, blocks);
        }
        // Only the second of two filters can work on what the first one made.
        let goes_on = two_cycles && modes.convert_one;
        let k = &self.constants.convert;
        for n in 0..2 {
            let wanted = needs.textures[n] || n == 0 && goes_on && needs.textures[1];
            if !wanted {
                continue;
            }
            if n == 1 && goes_on && modes.convert[1] {
                let [first, second] = &mut batch.textures;
                *second = *first;
                convert(second, k, blocks);
                continue;
            }
            let filter = Filter::new(modes, n);
            let next_pixel;
            let mut place = (&batch.s, &batch.t);
            let mut tile = n;
            if n == 1 && !two_cycles {
                // The second texture is the first one of the next pixel.
                next_pixel = batch.lod.next_pixel(modes, blocks);
                place = (&next_pixel[0], &next_pixel[1]);
                tile = 0;
            }
            let texture = &mut batch.textures[n];
            let has_average = modes.average && filter == Filter::Three;
            let mut read = |tile: usize, out: &mut [Wide; 4]| {
                let tile = (primitive.tile + tile) & 7;
                let textures = &mut self.textures;
                let all = (filter, Part::All);
                sample(textures, tile, all, place, count, out);
                if has_average {
                    average(textures, tile, Part::All, place, blocks, out);
                }
                if textures.tiles[tile].is_yuv() {
                    let mut chroma = [[[0; 8]; BLOCKS]; 4];
                    let part = (filter, Part::Chroma);
                    sample(textures, tile, part, place, count, &mut chroma);
                    if has_average {
                        average(textures, tile, Part::Chroma, place, blocks, &mut chroma);
                    }
                    for (out, chroma) in out.iter_mut().zip(&chroma[..2]) {
                        for b in 0..blocks {
                            out[b] = each(|i| chroma[b][i] - 128);
                        }
                    }
                }
            };
            if modes.lod {
                let tiles = &batch.lod.tiles[tile];
                // Most batches need one or two sizes.
                let mut sizes = tiles.as_flattened()[..count]
                    .iter()
                    .fold(0u32, |all, tile| all | 1 << tile);
                read(sizes.trailing_zeros() as usize, texture);
                sizes &= sizes - 1;
                while sizes != 0 {
                    let tile = sizes.trailing_zeros();
                    sizes &= sizes - 1;
                    read(tile as usize, &mut batch.other_size);
                    for (out, other) in texture.iter_mut().zip(&batch.other_size) {
                        for b in 0..blocks {
                            let is_it = each(|i| -i32::from(tiles[b][i] == tile as i32));
                            out[b] = each(|i| other[b][i] & is_it[i] | out[b][i] & !is_it[i]);
                        }
                    }
                }
            } else {
                read(tile, texture);
            }
            if modes.convert[if two_cycles { n } else { 0 }] {
                convert(texture, k, blocks);
            }
        }
    }
}

/// Turns U, V, Y and Y into colours. The combiner finishes the job.
#[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
fn convert(texture: &mut [Wide; 4], factors: &[i32; 4], blocks: usize) {
    // The factors are in the middle between two of the numbers that the command can hold.
    let k = factors.map(|k| 2 * k + 1);
    let [red, green, blue, alpha] = texture;
    for b in 0..blocks {
        let (u, v, y) = (red[b], green[b], blue[b]);
        red[b] = each(|i| nine_bits(y[i] + ((k[0] * v[i] + 0x80) >> 8)));
        green[b] = each(|i| nine_bits(y[i] + ((k[1] * u[i] + k[2] * v[i] + 0x80) >> 8)));
        blue[b] = each(|i| nine_bits(y[i] + ((k[3] * u[i] + 0x80) >> 8)));
        alpha[b] = y;
    }
}

/// Perspective: s / w and t / w. Divisions of floating-point numbers give the same bits
/// everywhere, and are much quicker than the table of the hardware, from which they differ
/// by less than the smallest step of a coordinate in most places.
#[inline(always)]
fn divide(batch: &mut Batch, blocks: usize) {
    for b in 0..blocks {
        let place: [Eight; 2] = perspective::<LARGEST>([&batch.s[b], &batch.t[b]], &batch.w[b]);
        [batch.s[b], batch.t[b]] = place;
    }
}

impl Filter {
    fn new(modes: &Modes, cycle: usize) -> Self {
        let is_converted = modes.convert[if modes.cycle == Cycle::Two { cycle } else { 0 }];
        match (modes.bilinear, is_converted) {
            (false, _) => Self::Nearest,
            // The conversion takes the place of the filter, but not of the way to the texels.
            (true, true) => Self::Corner,
            (true, false) => Self::Three,
        }
    }
}
