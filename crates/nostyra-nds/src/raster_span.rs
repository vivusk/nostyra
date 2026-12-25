//! One line of a polygon: the innermost loop of the 3D picture.

/// What to do in a loop; each combination is compiled on its own.
pub const TEXTURED: u32 = 1;
/// The colour changes along the line, or is not white.
pub const SHADED: u32 = 2;
/// W is not the same everywhere.
pub const PERSPECTIVE: u32 = 4;
/// Depth is W instead of Z.
pub const BY_W: u32 = 8;
/// Anything else: translucent, clamped or mirrored textures, other ways to combine colours.
pub const GENERAL: u32 = 16;
pub const MODES: usize = 32;

/// Bits of the attributes of a pixel: the last opaque polygon's number, the last translucent
/// one's from bit 8, and flags.
pub const BLENDED: u32 = 1 << 15;
pub const FOG: u32 = 1 << 16;
const NUMBERS: u32 = 0x3F3F | BLENDED;

/// Values at one end of a line.
#[derive(Clone, Copy, Default)]
pub struct End {
    /// At most 16 bits; see `Paint::w_shift`.
    pub w: u32,
    pub z: i32,
    /// Red, green, blue with 9 bits, S and T with 4 fraction bits.
    pub values: [i32; 5],
}

/// How to treat texture coordinates outside of the texture.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Wrap {
    #[default]
    Repeat,
    Mirror,
    Clamp,
}

impl Wrap {
    #[inline(always)]
    fn apply(self, at: i32, mask: i32) -> i32 {
        match self {
            Self::Repeat => at & mask,
            Self::Mirror if at & (mask + 1) != 0 => !at & mask,
            Self::Mirror => at & mask,
            Self::Clamp => at.clamp(0, mask),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Combine {
    #[default]
    Modulate,
    Decal,
    Toon,
    Highlight,
}

/// What is the same for the whole polygon.
pub struct Paint<'a> {
    pub texels: &'a [u32],
    pub width_bits: u32,
    pub masks: [i32; 2],
    pub wraps: [Wrap; 2],
    pub combine: Combine,
    pub toon: &'a [u32; 32],
    pub alpha: u32,
    /// Smallest alpha that is drawn.
    pub least_alpha: u32,
    /// The polygon's number, and `FOG`.
    pub number: u32,
    pub blends: bool,
    /// Translucent pixels count for the depth, too.
    pub sets_depth: bool,
    /// Draws where the depth is about the same instead of less.
    pub at_same_depth: bool,
    pub w_shift: u32,
}

/// The part of a line of the picture that the polygon covers.
pub struct Row<'a> {
    pub colors: &'a mut [u32],
    pub depths: &'a mut [u32],
    pub marks: &'a mut [u32],
}

/// Bits of the factor between both ends.
const FINE: u32 = 8;
const LINEAR: u32 = 14;

pub type Draw = fn(&Paint<'_>, Row<'_>, &End, &End);

pub static DRAW: [Draw; MODES] = [
    draw::<0>, draw::<1>, draw::<2>, draw::<3>, draw::<4>, draw::<5>, draw::<6>, draw::<7>,
    draw::<8>, draw::<9>, draw::<10>, draw::<11>, draw::<12>, draw::<13>, draw::<14>, draw::<15>,
    draw::<16>, draw::<17>, draw::<18>, draw::<19>, draw::<20>, draw::<21>, draw::<22>, draw::<23>,
    draw::<24>, draw::<25>, draw::<26>, draw::<27>, draw::<28>, draw::<29>, draw::<30>, draw::<31>,
];

/// `((a + 1) * (b + 1) - 1) / 64` for three colours of 6 bits.
#[inline(always)]
fn modulate(a: u32, [r, g, b]: [u32; 3]) -> u32 {
    let one = |at: u32, by: u32| ((((a >> at & 63) + 1) * (by + 1) - 1) >> 6) << at;
    one(0, r) | one(8, g) | one(16, b)
}

fn draw<const MODE: u32>(paint: &Paint<'_>, row: Row<'_>, left: &End, right: &End) {
    let has = |bit: u32| MODE & bit != 0;
    let length = row.colors.len().min(256) as u32;
    let steps: [i32; 5] = std::array::from_fn(|i| right.values[i] - left.values[i]);
    // The factor is `near / (near + far)`; both change evenly.
    let (mut near, mut far) = (0, length * right.w);
    let linear = (1 << 22) / length.max(1);
    let bits = if has(PERSPECTIVE) { FINE } else { LINEAR };
    // With 7 more bits of fraction.
    let mut z = left.z << 7;
    let z_step = (((right.z - left.z) << 7) as i64 / i64::from(length.max(1))) as i32;
    let w_range = right.w as i32 - left.w as i32;

    let pixels = row.colors.iter_mut().zip(row.depths).zip(row.marks);
    for (i, ((color, depth), mark)) in (0..length).zip(pixels) {
        let factor = if has(PERSPECTIVE) {
            let factor = (near << FINE) / (near + far).max(1);
            near += left.w;
            far -= right.w;
            factor as i32
        } else {
            ((i * linear) >> (22 - LINEAR)) as i32
        };
        let here = if has(BY_W) {
            (((left.w as i32 + ((w_range * factor) >> bits)) as u32) << paint.w_shift)
                .min(0xFF_FFFF)
        } else {
            let here = (z >> 7) as u32;
            z += z_step;
            here
        };
        if has(GENERAL) && paint.at_same_depth {
            if here.abs_diff(*depth) > 0x200 {
                continue;
            }
        } else if here >= *depth {
            continue;
        }
        let value = |k: usize| left.values[k] + ((steps[k] * factor) >> bits);

        let texel = if has(TEXTURED) {
            let (s, t) = (value(3) >> 4, value(4) >> 4);
            let [across, down] = paint.masks;
            let (s, t) = if has(GENERAL) {
                (
                    paint.wraps[0].apply(s, across),
                    paint.wraps[1].apply(t, down),
                )
            } else {
                (s & across, t & down)
            };
            let at = (t << paint.width_bits | s) as usize;
            match paint.texels.get(at) {
                Some(0) | None if !has(GENERAL) || paint.combine != Combine::Decal => continue,
                Some(&texel) => texel,
                None => 0,
            }
        } else {
            0x1F3F_3F3F
        };
        let shade = |k: usize| (value(k) as u32 >> 3) & 63;
        if !has(GENERAL) {
            *color = if has(SHADED) {
                modulate(texel, [shade(0), shade(1), shade(2)]) | 31 << 24
            } else {
                texel
            };
            *depth = here;
            *mark = paint.number;
            continue;
        }

        let shades = [shade(0), shade(1), shade(2)];
        let texel_alpha = texel >> 24;
        let (mixed, alpha) = match paint.combine {
            Combine::Decal => {
                let part = |k: usize| {
                    let from = texel >> (8 * k) & 63;
                    match texel_alpha {
                        0 => shades[k],
                        31 => from,
                        alpha => (from * alpha + shades[k] * (31 - alpha)) >> 5,
                    }
                };
                (part(0) | part(1) << 8 | part(2) << 16, paint.alpha)
            }
            combine => {
                let alpha = ((texel_alpha + 1) * (paint.alpha + 1) - 1) >> 5;
                let toon = paint.toon[(shades[0] >> 1) as usize & 31];
                let toon = [toon & 63, toon >> 8 & 63, toon >> 16 & 63];
                let mixed = match combine {
                    Combine::Toon => modulate(texel, toon),
                    Combine::Highlight => {
                        let base = modulate(texel, [shades[0]; 3]);
                        let part = |k: usize| ((base >> (8 * k) & 63) + toon[k]).min(63) << (8 * k);
                        part(0) | part(1) | part(2)
                    }
                    _ => modulate(texel, shades),
                };
                (mixed, alpha)
            }
        };
        if alpha < paint.least_alpha {
            continue;
        }
        if alpha == 31 {
            *color = mixed | 31 << 24;
            *depth = here;
            *mark = paint.number;
            continue;
        }
        let number = (paint.number & 63) << 8 | BLENDED;
        if *mark & (0x3F00 | BLENDED) == number {
            continue;
        }
        *mark = *mark & (NUMBERS & 0x3F) | number | *mark & paint.number & FOG;
        if paint.sets_depth {
            *depth = here;
        }
        let behind = *color >> 24;
        *color = if behind == 0 || !paint.blends {
            mixed | alpha << 24
        } else {
            let part = |at: u32| {
                ((mixed >> at & 63) * (alpha + 1) + (*color >> at & 63) * (31 - alpha)) >> 5 << at
            };
            part(0) | part(8) | part(16) | alpha.max(behind) << 24
        };
    }
}
