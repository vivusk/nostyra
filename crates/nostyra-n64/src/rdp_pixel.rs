//! The pixel pipeline.
//!
//! Pixels are worked on in batches: each step goes over all of them before the next one
//! begins. The settings are looked at once per batch, and the compiler can turn the loops
//! into vector instructions. Pixels of one triangle never lie on top of each other, so the
//! order inside of a batch makes no difference.

use crate::memory::Ram;
use crate::rdp_combine::Sources;
use crate::rdp_depth;
use crate::rdp_lod::Lod;
use crate::rdp_modes::{Blend, Cycle, Modes};
use crate::rdp_pipeline::{Image, Pipeline};

/// Pixels per batch.
pub const BATCH: usize = 64;
/// One block more than needed: pixels are added eight at a time, also at an odd place.
pub const BLOCKS: usize = BATCH / 8 + 1;
pub type Eight = [i32; 8];
pub type Wide = [Eight; BLOCKS];

const NONE: Wide = [[0; 8]; BLOCKS];
/// In place of inputs that are not there. The hardware takes what is left of the pixel before,
/// or of another triangle: nothing that a game could use.
static NOTHING: [Wide; 4] = [NONE; 4];

#[inline(always)]
pub fn each(f: impl FnMut(usize) -> i32) -> Eight {
    std::array::from_fn(f)
}

/// Goes through all pixels: `out = f(block, lane)`. The value may read what it writes over.
macro_rules! for_all {
    ($blocks:expr, $out:expr, |$b:ident, $i:ident| $value:expr) => {
        for $b in 0..$blocks {
            let value = each(|$i| $value);
            $out[$b] = value;
        }
    };
}

pub struct Batch {
    pub count: usize,
    pub x: Wide,
    pub y: Wide,
    /// The place in the picture, counted in pixels.
    pub at: Wide,
    pub depth: Wide,
    /// How much of the pixel is covered, 0 to 8.
    pub coverage: Wide,
    /// Whether the first of the eight points is covered.
    pub centre: Wide,
    pub shade: [Wide; 4],
    pub s: Wide,
    pub t: Wide,
    pub w: Wide,
    pub lod: Lod,

    pub(crate) textures: [[Wide; 4]; 2],
    pub(crate) other_size: [Wide; 4],
    colour: [Wide; 4],
    combined: [Wide; 4],
    noise: Wide,
    /// What is in the picture already.
    pub(crate) old: [Wide; 3],
    pub(crate) old_coverage: Wide,
    /// All bits set where the pixel is still to be written.
    pub(crate) alive: Wide,
    /// The pixel is not in front of everything around it.
    pub(crate) farther: Wide,
    pub(crate) slope: Wide,
    /// The pixel and what is in the picture cover more than all of it.
    pub(crate) overflow: Wide,
    /// How much less alpha and coverage count in the blender, because one of the surfaces is
    /// steeper than the other.
    pub(crate) shifts: [Wide; 2],
}

impl Batch {
    pub fn new() -> Self {
        Self {
            count: 0,
            x: NONE,
            y: NONE,
            at: NONE,
            depth: NONE,
            coverage: NONE,
            centre: NONE,
            shade: [NONE; 4],
            s: NONE,
            t: NONE,
            w: NONE,
            lod: Lod::new(),
            textures: [[NONE; 4]; 2],
            other_size: [NONE; 4],
            colour: [NONE; 4],
            combined: [NONE; 4],
            noise: NONE,
            old: [NONE; 3],
            old_coverage: NONE,
            alive: NONE,
            farther: NONE,
            slope: NONE,
            overflow: NONE,
            shifts: [NONE; 2],
        }
    }
}

/// What does not change within a triangle or rectangle.
#[derive(Clone, Copy, Default)]
pub struct Primitive {
    pub tile: usize,
    /// The smallest size of the texture, counted from the largest.
    pub last_size: u32,
    pub has_texture: bool,
    pub has_depth: bool,
    pub depth_slope: u32,
}

const MAGIC_SQUARE: [[i32; 4]; 4] = [[0, 6, 1, 7], [4, 2, 5, 3], [3, 5, 2, 4], [7, 1, 6, 0]];
const BAYER: [[i32; 4]; 4] = [[0, 4, 1, 5], [4, 0, 5, 1], [3, 7, 2, 6], [7, 3, 6, 2]];

impl Pipeline {
    /// Draws all pixels that are waiting.
    #[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
    pub(crate) fn flush(&mut self, primitive: &Primitive, ram: &mut Ram) {
        let batch = &mut *self.batch;
        let count = std::mem::take(&mut batch.count);
        if count == 0 {
            return;
        }
        let modes = &self.modes;
        let blocks = count.div_ceil(8);
        let two_cycles = modes.cycle == Cycle::Two;

        // Lanes behind the last pixel do nothing.
        for (n, alive) in batch.alive.as_flattened_mut()[..blocks * 8]
            .iter_mut()
            .enumerate()
        {
            *alive = -i32::from(n < count);
        }
        let covered = if modes.antialias {
            &batch.coverage
        } else {
            &batch.centre
        };
        for_all!(blocks, batch.alive, |b, i| batch.alive[b][i]
            & -i32::from(covered[b][i] != 0));

        if modes.read_image || modes.shows_image {
            read_image(batch, count, &self.image, ram);
        }
        if !modes.read_image {
            batch.old_coverage[..blocks].fill([7; 8]);
        }
        // Pixels know their place in RAM as a part of the picture.
        let first_pixel = self.image.address >> self.image.size.saturating_sub(1);
        let depth_address = self.depth_address.wrapping_sub(first_pixel * 2);
        if modes.primitive_depth {
            batch.depth[..blocks].fill([self.depth; 8]);
        } else if !primitive.has_depth {
            batch.depth[..blocks].fill([0; 8]);
        }
        let slope = if modes.primitive_depth {
            self.depth_slope
        } else {
            primitive.depth_slope
        };
        // Depth is compared with the coverage that alpha has changed. Where it does not, the
        // rest is not needed for what is hidden.
        let is_late =
            modes.coverage_times_alpha || modes.alpha_from_coverage && modes.depth_mode == 1;
        if !is_late && !rdp_depth::compare(batch, count, modes, slope, depth_address, ram) {
            return;
        }

        let needs = self.combiner.needs[usize::from(two_cycles)];
        let has_texture = primitive.has_texture
            && (modes.lod || needs.lod_fraction || needs.textures != [false; 2]);
        if has_texture {
            self.read_textures(primitive, count);
        }
        let batch = &mut *self.batch;
        let modes = &self.modes;
        let combiner = &self.combiner;
        if needs.noise {
            for value in &mut batch.noise.as_flattened_mut()[..count] {
                *value = (random(&mut self.noise) & 7 << 6 | 0x20) as i32;
            }
        }

        let [texture0, texture1] = &batch.textures;
        let mut sources = Sources {
            constants: &self.constants,
            textures: if has_texture {
                [texture0, texture1]
            } else {
                [&NOTHING; 2]
            },
            shade: &batch.shade,
            noise: &batch.noise,
            lod_fraction: if has_texture {
                &batch.lod.fraction
            } else {
                &NONE
            },
        };
        if two_cycles {
            sources.combine(combiner, 0, blocks, &NOTHING, &mut batch.combined);
            // The two change places on the way.
            sources.textures.swap(0, 1);
        }
        let combined = if two_cycles {
            &batch.combined
        } else {
            &NOTHING
        };
        sources.combine(combiner, 1, blocks, combined, &mut batch.colour);
        if modes.key {
            sources.key(combiner, blocks, combined, &mut batch.colour);
        }
        for channel in &mut batch.colour {
            for_all!(blocks, channel, |b, i| channel[b][i].clamp(0, 255));
        }

        // With two cycles, the alpha of the first one is compared.
        let mut compared = NONE;
        if modes.compare_alpha && two_cycles {
            for_all!(blocks, compared, |b, i| {
                let alpha = batch.combined[3][b][i].clamp(0, 255);
                let coverage = batch.coverage[b][i];
                let alpha = match (modes.alpha_from_coverage, modes.coverage_times_alpha) {
                    (false, _) => alpha,
                    (true, false) => coverage << 5,
                    (true, true) => (one(alpha) * coverage + 4) >> 3,
                };
                alpha.min(255)
            });
        }
        fix_alpha(batch, blocks, modes, &mut self.noise);
        if is_late && !rdp_depth::compare(batch, count, modes, slope, depth_address, ram) {
            return;
        }
        if modes.compare_alpha {
            let compared = if two_cycles {
                &compared
            } else {
                &batch.colour[3]
            };
            let limit = self.constants.blend[3];
            for (alive, compared) in batch.alive.iter_mut().zip(compared).take(blocks) {
                let limits = if modes.alpha_noise {
                    each(|_| (random(&mut self.noise) & 0xFF) as i32)
                } else {
                    [limit; 8]
                };
                *alive = each(|i| alive[i] & -i32::from(compared[i] >= limits[i]));
            }
        }
        blend(
            batch,
            blocks,
            modes,
            &self.constants.fog,
            &self.constants.blend,
        );
        if modes.colour_dither != 3 {
            dither(batch, blocks, modes, &mut self.noise);
        }
        write_image(batch, count, &self.image, ram);
        if modes.write_depth {
            rdp_depth::write(batch, count, depth_address, ram);
        }
    }
}

pub fn random(state: &mut u32) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state >> 8
}

/// s / w and t / w, from -LIMIT to LIMIT - 1.
#[inline(always)]
pub fn perspective<const LIMIT: i32>(coordinates: [&Eight; 2], w: &Eight) -> [Eight; 2] {
    let scale: [f32; 8] = std::array::from_fn(|i| 32768.0 / w[i].max(1) as f32);
    coordinates.map(|coordinate| {
        each(|i| {
            let value = coordinate[i] as f32 * scale[i];
            (value as i32).clamp(-LIMIT, LIMIT - 1)
        })
    })
}

fn read_image(batch: &mut Batch, count: usize, image: &Image, ram: &Ram) {
    let [red, green, blue] = &mut batch.old;
    let old = red
        .as_flattened_mut()
        .iter_mut()
        .zip(green.as_flattened_mut())
        .zip(blue.as_flattened_mut())
        .zip(batch.old_coverage.as_flattened_mut());
    let places = &batch.at.as_flattened()[..count];
    match image.size {
        2 => {
            for (at, (((red, green), blue), coverage)) in places.iter().zip(old) {
                let at = *at as u32 * 2;
                let raw = i32::from(ram.read16(at));
                let hidden = ram.hidden[(at as usize / 2) & (crate::memory::RAM / 2 - 1)];
                *red = raw >> 8 & 0xF8;
                *green = raw >> 3 & 0xF8;
                *blue = raw << 2 & 0xF8;
                *coverage = (raw & 1) << 2 | i32::from(hidden & 3);
            }
        }
        3 => {
            for (at, (((red, green), blue), coverage)) in places.iter().zip(old) {
                let [r, g, b, a] = ram.read32(*at as u32 * 4).to_be_bytes();
                *red = r.into();
                *green = g.into();
                *blue = b.into();
                *coverage = i32::from(a >> 5);
            }
        }
        _ => {
            for (at, (((red, green), blue), coverage)) in places.iter().zip(old) {
                let value = i32::from(ram.read8(*at as u32));
                (*red, *green, *blue, *coverage) = (value, value, value, 7);
            }
        }
    }
}

/// Coverage and alpha can stand in for each other. An alpha of 255 counts as one after this.
#[inline(always)]
fn fix_alpha(batch: &mut Batch, blocks: usize, modes: &Modes, noise: &mut u32) {
    let alpha = &mut batch.colour[3];
    let coverage = &mut batch.coverage;
    if modes.coverage_times_alpha {
        for (b, alpha) in alpha[..blocks].iter_mut().enumerate() {
            let product = each(|i| (one(alpha[i]) * coverage[b][i] + 4) >> 3);
            coverage[b] = each(|i| product[i] >> 5 & 15);
            if modes.alpha_from_coverage {
                *alpha = product;
            }
            if modes.antialias {
                batch.alive[b] = each(|i| batch.alive[b][i] & -i32::from(coverage[b][i] != 0));
            }
        }
    } else if modes.alpha_from_coverage {
        for_all!(blocks, alpha, |b, i| coverage[b][i] << 5);
    }
    if modes.alpha_dither != 3 {
        for (b, alpha) in alpha[..blocks].iter_mut().enumerate() {
            let (x, y) = (&batch.x[b], &batch.y[b]);
            let pattern = match modes.alpha_dither {
                2 => each(|_| (random(noise) & 7) as i32),
                mode => {
                    let table = if modes.colour_dither & 1 == 0 {
                        &MAGIC_SQUARE
                    } else {
                        &BAYER
                    };
                    let invert = if mode == 1 { 7 } else { 0 };
                    each(|i| table[y[i] as usize & 3][x[i] as usize & 3] ^ invert)
                }
            };
            if !modes.alpha_from_coverage {
                *alpha = each(|i| (alpha[i] + pattern[i]).min(255));
            }
            let shade = &mut batch.shade[3][b];
            *shade = each(|i| (shade[i] + pattern[i]).min(255));
        }
    }
    if !modes.alpha_from_coverage {
        for_all!(blocks, alpha, |b, i| one(alpha[b][i]));
    }
}

#[inline(always)]
fn one(alpha: i32) -> i32 {
    alpha + ((alpha + 1) >> 8)
}

/// The blender: mixes the pixel with the picture, fog and so on. Works out the new coverage
/// too.
#[inline(always)]
fn blend(batch: &mut Batch, blocks: usize, modes: &Modes, fog: &[i32; 4], fixed: &[i32; 4]) {
    let steps = if modes.cycle == Cycle::Two {
        &modes.blend[..]
    } else {
        &modes.blend[..1]
    };
    let Some((last, before)) = steps.split_last() else {
        return;
    };
    for b in 0..blocks {
        let mut colour: [Eight; 3] = std::array::from_fn(|channel| batch.colour[channel][b]);
        let input = |select: u8, colour: &[Eight; 3], channel: usize| match select {
            0 => colour[channel],
            1 => batch.old[channel][b],
            2 => [fixed[channel]; 8],
            _ => [fog[channel]; 8],
        };
        // Both factors have five bits.
        let factors = |blend: &Blend, is_last: bool| {
            let a = match blend.a {
                0 => each(|i| batch.colour[3][b][i] >> 3),
                1 => [fog[3] >> 3; 8],
                2 => each(|i| batch.shade[3][b][i] >> 3),
                _ => [0; 8],
            };
            // An alpha of one is only known to the last step, and only next to its opposite.
            let a = if is_last && blend.b == 0 {
                a
            } else {
                each(|i| a[i].min(31))
            };
            // Coverage has three bits, and then both have no more.
            let [less_a, less_other] = [&batch.shifts[0][b], &batch.shifts[1][b]];
            let a = if blend.b == 1 {
                each(|i| a[i] >> less_a[i] & !3)
            } else {
                a
            };
            let other = match blend.b {
                0 => each(|i| 31 - a[i]),
                1 => each(|i| batch.old_coverage[b][i] << 2 >> less_other[i] | 3),
                2 => [31; 8],
                _ => [0; 8],
            };
            (a, other)
        };
        for step in before {
            let (a, other) = factors(step, false);
            colour = std::array::from_fn(|channel| {
                let p = input(step.p, &colour, channel);
                let m = input(step.m, &colour, channel);
                each(|i| (p[i] * a[i] + m[i] * (other[i] + 1)) >> 5 & 0xFF)
            });
        }

        let coverage = &mut batch.coverage[b];
        let old_coverage = &batch.old_coverage[b];
        let sum = each(|i| coverage[i] + old_coverage[i]);
        let is_full = each(|i| -(sum[i] >> 3 & 1));
        let overflow = &batch.overflow[b];
        let blends = if modes.force_blend {
            [-1; 8]
        } else if modes.antialias {
            each(|i| !overflow[i] & batch.farther[b][i])
        } else {
            [0; 8]
        };
        let incoming = colour;
        let any = blends.iter().fold(0, |any, lane| any | lane);
        if any != 0 {
            let (a, other) = factors(last, true);
            let mixed = std::array::from_fn(|channel| {
                let p = input(last.p, &colour, channel);
                let m = input(last.m, &colour, channel);
                let sum = each(|i| p[i] * a[i] + m[i] * (other[i] + 1));
                let mixed = if modes.force_blend {
                    each(|i| sum[i] >> 5 & 0xFF)
                } else {
                    // On edges, the factors need not add up to one.
                    each(|i| (sum[i] as f32 / (a[i] + other[i] + 1) as f32) as i32 & 0xFF)
                };
                each(|i| mixed[i] & blends[i] | p[i] & !blends[i])
            });
            colour = mixed;
        } else {
            colour = std::array::from_fn(|channel| input(last.p, &colour, channel));
        }
        if modes.colour_on_coverage {
            colour = std::array::from_fn(|channel| {
                let m = input(last.m, &incoming, channel);
                each(|i| colour[channel][i] & overflow[i] | m[i] & !overflow[i])
            });
        }
        *coverage = match modes.coverage_mode {
            0 => each(|i| {
                let clamped = sum[i] & 7 | is_full[i] & 7;
                clamped & blends[i] | ((coverage[i] - 1) & 7) & !blends[i]
            }),
            1 => each(|i| sum[i] & 7),
            2 => [7; 8],
            _ => *old_coverage,
        };
        for (channel, colour) in colour.into_iter().enumerate() {
            batch.colour[channel][b] = colour;
        }
    }
}

/// Makes up for the lower bits that a picture with 16 bits per pixel has no room for.
#[inline(always)]
fn dither(batch: &mut Batch, blocks: usize, modes: &Modes, noise: &mut u32) {
    let table = if modes.colour_dither == 0 {
        &MAGIC_SQUARE
    } else {
        &BAYER
    };
    for b in 0..blocks {
        let (x, y) = (&batch.x[b], &batch.y[b]);
        let mut pattern = each(|i| table[y[i] as usize & 3][x[i] as usize & 3]);
        for colour in &mut batch.colour[..3] {
            if modes.colour_dither == 2 {
                pattern = each(|_| (random(noise) & 7) as i32);
            }
            let colour = &mut colour[b];
            *colour = each(|i| {
                let up = -i32::from(colour[i] & 7 > pattern[i]);
                let brighter = ((colour[i] & 0xF8) + 8).min(255);
                brighter & up | colour[i] & !up
            });
        }
    }
}

fn write_image(batch: &mut Batch, count: usize, image: &Image, ram: &mut Ram) {
    let blocks = count.div_ceil(8);
    // Packed first, eight at a time.
    let mut packed = [[0; 8]; BLOCKS];
    let [red, green, blue, _] = &batch.colour;
    let coverage = &batch.coverage;
    match image.size {
        2 => for_all!(blocks, packed, |b, i| (red[b][i] & 0xF8) << 8
            | (green[b][i] & 0xF8) << 3
            | (blue[b][i] & 0xF8) >> 2
            | coverage[b][i] >> 2),
        3 => for_all!(blocks, packed, |b, i| red[b][i] << 24
            | green[b][i] << 16
            | blue[b][i] << 8
            | coverage[b][i] << 5),
        _ => packed = *red,
    }
    let pixels = packed.as_flattened()[..count]
        .iter()
        .zip(batch.at.as_flattened())
        .zip(batch.alive.as_flattened())
        .zip(coverage.as_flattened());
    match image.size {
        2 => {
            for (((value, at), alive), coverage) in pixels {
                if *alive != 0 {
                    let at = *at as u32 * 2;
                    ram.write16(at, *value as u16);
                    ram.hidden[(at as usize / 2) & (crate::memory::RAM / 2 - 1)] =
                        (coverage & 3) as u8;
                }
            }
        }
        3 => {
            for (((value, at), alive), _) in pixels {
                if *alive != 0 {
                    ram.write32(*at as u32 * 4, *value as u32);
                }
            }
        }
        _ => {
            for (((value, at), alive), _) in pixels {
                if *alive != 0 {
                    ram.write8(*at as u32, *value as u8);
                }
            }
        }
    }
}
