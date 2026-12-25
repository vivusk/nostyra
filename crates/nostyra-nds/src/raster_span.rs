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
/// Some borders let through what lies behind them; see `COVERAGE`.
pub const LAYERED: u32 = 32;
const MODES: usize = 64;

/// Bits of the attributes of a pixel: the last opaque polygon's number, the last translucent
/// one's from bit 8, and flags.
pub const BLENDED: u32 = 1 << 15;
pub const FOG: u32 = 1 << 16;
/// On the border of an opaque polygon.
pub const EDGE: u32 = 1 << 17;
/// Set by every polygon, so that one can see where it was drawn.
pub const FRESH: u32 = 1 << 18;
/// How much of the pixel the polygon covers, from 1 to 31; 0 for all of it.
pub const COVERAGE: u32 = 31 << 19;
/// The number of the last shadow whose far side lies behind the pixel, from bit 24 on.
const SHADOW: u32 = 0xFF << 24;
/// The first of these numbers.
pub const FIRST_SHADOW: u32 = 1 << 24;

/// A pixel behind another one.
#[derive(Clone, Copy, Default)]
pub struct Pixel {
    pub color: u32,
    pub depth: u32,
    pub mark: u32,
}

/// What a shadow polygon does.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Shadow {
    #[default]
    None,
    /// The far side only leaves marks, where something lies in front of it.
    Mask,
    /// The near side makes these pixels darker if it lies in front of them.
    Cast,
}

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
    pub shadow: Shadow,
    /// The shadow's number, as in a mark.
    pub shadow_number: u32,
}

/// The part of a line of the picture that the polygon covers.
pub struct Row<'a> {
    pub colors: &'a mut [u32],
    pub depths: &'a mut [u32],
    pub marks: &'a mut [u32],
    pub under: &'a mut [Pixel],
    /// Pixels of the line before the first one here, and the line's whole length.
    pub skipped: u32,
    pub length: u32,
}

/// Bits of the factor between both ends in perspective.
const FINE: u32 = 8;
/// Fraction bits of a step from pixel to pixel without it: enough for no error to reach a
/// 256th part of a value within a line.
const LINEAR: u32 = 34;

/// One divided by the length of a line.
static SHARES: [i64; 512] = {
    let mut shares = [0; 512];
    let mut length = 1;
    while length < shares.len() {
        shares[length] = (1 << LINEAR) / length as i64;
        length += 1;
    }
    shares
};

/// `value / length`, rounded down. Exact for values of up to 25 bits, which differences of
/// texture coordinates times a part of the length are, and lengths below 512.
#[inline(always)]
pub fn divide(value: i32, length: usize) -> i32 {
    // Rounded up for positive values, so that whole results come out as such.
    let share = SHARES[length & 511] + i64::from(value > 0);
    ((i64::from(value) * share) >> LINEAR) as i32
}

pub type Draw = fn(&Paint<'_>, Row<'_>, &End, &End);

pub static DRAW: [Draw; MODES] = [
    draw::<0>, draw::<1>, draw::<2>, draw::<3>, draw::<4>, draw::<5>, draw::<6>, draw::<7>,
    draw::<8>, draw::<9>, draw::<10>, draw::<11>, draw::<12>, draw::<13>, draw::<14>, draw::<15>,
    draw::<16>, draw::<17>, draw::<18>, draw::<19>, draw::<20>, draw::<21>, draw::<22>, draw::<23>,
    draw::<24>, draw::<25>, draw::<26>, draw::<27>, draw::<28>, draw::<29>, draw::<30>, draw::<31>,
    draw::<32>, draw::<33>, draw::<34>, draw::<35>, draw::<36>, draw::<37>, draw::<38>, draw::<39>,
    draw::<40>, draw::<41>, draw::<42>, draw::<43>, draw::<44>, draw::<45>, draw::<46>, draw::<47>,
    draw::<48>, draw::<49>, draw::<50>, draw::<51>, draw::<52>, draw::<53>, draw::<54>, draw::<55>,
    draw::<56>, draw::<57>, draw::<58>, draw::<59>, draw::<60>, draw::<61>, draw::<62>, draw::<63>,
];

/// `((a + 1) * (b + 1) - 1) / 64` for three colours of 6 bits.
#[inline(always)]
fn modulate(a: u32, [r, g, b]: [u32; 3]) -> u32 {
    let one = |at: u32, by: u32| ((((a >> at & 63) + 1) * (by + 1) - 1) >> 6) << at;
    one(0, r) | one(8, g) | one(16, b)
}

fn draw<const MODE: u32>(paint: &Paint<'_>, row: Row<'_>, left: &End, right: &End) {
    let has = |bit: u32| MODE & bit != 0;
    let length = row.length.clamp(1, 256);
    let skipped = row.skipped.min(length);
    let under = row.under;
    let steps: [i32; 5] = std::array::from_fn(|i| right.values[i] - left.values[i]);
    // The factor is `near / (near + far)`; both change evenly.
    let (mut near, mut far) = (skipped * left.w, (length - skipped) * right.w);
    let share = SHARES[length as usize & 511];
    // Rounded up, so that whole values come out as such.
    let even = steps.map(|step| i64::from(step) * (share + i64::from(step > 0)));
    // With 7 more bits of fraction.
    let mut z = left.z << 7;
    let z_step = ((right.z - left.z) << 7) / length as i32;
    z += z_step * skipped as i32;
    let w_range = right.w as i32 - left.w as i32;

    let pixels = row.colors.iter_mut().zip(row.depths).zip(row.marks);
    for (n, ((color, depth), mark)) in (0..256usize).zip(pixels) {
        let factor = if has(PERSPECTIVE) {
            let factor = (near << FINE) / (near + far).max(1);
            near += left.w;
            far -= right.w;
            factor as i32
        } else {
            // W is the same everywhere.
            0
        };
        let here = if has(BY_W) {
            (((left.w as i32 + ((w_range * factor) >> FINE)) as u32) << paint.w_shift)
                .min(0xFF_FFFF)
        } else {
            let here = (z >> 7) as u32;
            z += z_step;
            here
        };
        let is_seen = |depth: u32| {
            if has(GENERAL) && paint.at_same_depth {
                here.abs_diff(depth) <= 0x200
            } else {
                here < depth
            }
        };
        // It may still be seen through the border of a polygon in front of it.
        let is_on_top = is_seen(*depth);
        let is_general = has(GENERAL);
        let is_covered = has(LAYERED) && (is_general || !is_on_top) && *mark & COVERAGE != 0;
        let is_below = is_covered && under.get(n).is_some_and(|pixel| is_seen(pixel.depth));
        if is_general && paint.shadow == Shadow::Mask {
            if !is_on_top {
                *mark = *mark & !SHADOW | paint.shadow_number;
            }
            if let Some(pixel) = under
                .get_mut(n)
                .filter(|_| has(LAYERED) && is_covered && !is_below)
            {
                pixel.mark = pixel.mark & !SHADOW | paint.shadow_number;
            }
            continue;
        }
        if !is_on_top && !is_below {
            continue;
        }
        let value = |k: usize| {
            let step = if has(PERSPECTIVE) {
                (steps[k] * factor) >> FINE
            } else {
                ((even[k] * i64::from(n as u32 + skipped)) >> LINEAR) as i32
            };
            left.values[k] + step
        };

        // Most pixels of a shadow's sides are not in the shadow.
        if is_general
            && paint.shadow == Shadow::Cast
            && !is_covered
            && *mark & SHADOW != paint.shadow_number
        {
            continue;
        }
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
            let new = Pixel {
                color: if has(SHADED) {
                    modulate(texel, [shade(0), shade(1), shade(2)]) | 31 << 24
                } else {
                    texel
                },
                depth: here,
                mark: paint.number,
            };
            if is_on_top {
                (*color, *depth, *mark) = (new.color, new.depth, new.mark);
            } else if let Some(pixel) = under.get_mut(n).filter(|_| has(LAYERED)) {
                *pixel = new;
            }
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
        if alpha == 31 && paint.shadow == Shadow::None {
            let new = Pixel {
                color: mixed | 31 << 24,
                depth: here,
                mark: paint.number,
            };
            if is_on_top {
                (*color, *depth, *mark) = (new.color, new.depth, new.mark);
            } else if let Some(pixel) = under.get_mut(n).filter(|_| has(LAYERED)) {
                *pixel = new;
            }
            continue;
        }
        if is_on_top {
            lay_over(paint, [color, depth, mark], mixed | alpha << 24, here);
        }
        if let Some(pixel) = under.get_mut(n).filter(|_| has(LAYERED) && is_below) {
            let Pixel { color, depth, mark } = pixel;
            lay_over(paint, [color, depth, mark], mixed | alpha << 24, here);
        }
    }
}

/// A translucent pixel comes in front of another one.
fn lay_over(paint: &Paint<'_>, target: [&mut u32; 3], new: u32, here: u32) {
    let [color, depth, mark] = target;
    if paint.shadow == Shadow::Cast {
        // Nothing throws a shadow on itself.
        if *mark & SHADOW != paint.shadow_number || (*mark ^ paint.number) & 63 == 0 {
            return;
        }
        *mark &= !SHADOW;
    }
    let number = (paint.number & 63) << 8 | BLENDED;
    if *mark & (0x3F00 | BLENDED) == number {
        return;
    }
    *mark = *mark & !(0x3F00 | FOG) | number | *mark & paint.number & FOG;
    if paint.sets_depth {
        *depth = here;
    }
    let behind = *color >> 24;
    let alpha = new >> 24;
    *color = if behind == 0 {
        new
    } else if !paint.blends {
        new & 0xFF_FFFF | alpha.max(behind) << 24
    } else {
        let part = |at: u32| {
            ((new >> at & 63) * (alpha + 1) + (*color >> at & 63) * (31 - alpha)) >> 5 << at
        };
        part(0) | part(8) | part(16) | alpha.max(behind) << 24
    };
}
