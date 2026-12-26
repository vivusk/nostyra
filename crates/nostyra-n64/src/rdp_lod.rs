//! Level of detail: which of the sizes of a texture a pixel takes, and how far it is on the
//! way to the next one.

use crate::rdp_modes::{Cycle, Modes};
use crate::rdp_pixel::{each, perspective, Eight, Wide, BLOCKS};

/// One texel per pixel, in the units of the coordinates.
const ONE: i32 = 32;
/// Coordinates have 16 bits, but one more until the steps are known.
pub const LARGEST: i32 = 0x8000;
const TOO_LARGE: i32 = 2 * LARGEST;

pub struct Lod {
    /// s, t and w one pixel to the right, and one line below. With one cycle there is no time
    /// for that line, and the second pixel to the right takes its place.
    pub neighbours: [[Wide; 3]; 2],
    /// Which tile the two textures come from, counted from the one of the triangle.
    pub tiles: [Wide; 2],
    /// 255 is nearly the next size. Below 0 the difference to it is made stronger.
    pub fraction: Wide,
}

impl Lod {
    pub fn new() -> Self {
        const NONE: Wide = [[0; 8]; BLOCKS];
        Self {
            neighbours: [[NONE; 3]; 2],
            tiles: [NONE; 2],
            fraction: NONE,
        }
    }

    /// `own` are s, t and w of the pixels.
    #[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
    pub fn find(&mut self, own: [&Wide; 3], blocks: usize, modes: &Modes, lowest: i32, last: u32) {
        let last = last as i32;
        let (detail, sharpen) = (modes.detail, modes.sharpen);
        for b in 0..blocks {
            let place = |[s, t, w]: [&Wide; 3]| {
                if modes.perspective {
                    perspective::<TOO_LARGE>([&s[b], &t[b]], &w[b])
                } else {
                    [s[b], t[b]]
                }
            };
            let [first, second] = self
                .neighbours
                .each_ref()
                .map(|next| place(next.each_ref()));
            let mut step: Eight = [0; 8];
            let mut compare = |from: &[Eight; 2], to: &[Eight; 2]| {
                for (from, to) in from.iter().zip(to) {
                    step = each(|i| {
                        // What does not fit is far away.
                        let is_out = |value: i32| value == -TOO_LARGE || value == TOO_LARGE - 1;
                        if is_out(from[i]) | is_out(to[i]) {
                            0x7FFF
                        } else {
                            step[i].max((to[i] - from[i]).abs())
                        }
                    });
                }
            };
            if modes.cycle == Cycle::Two {
                let own = place(own);
                compare(&own, &first);
                compare(&own, &second);
            } else {
                compare(&first, &second);
            }
            for i in 0..8 {
                let step = step[i].clamp(lowest, 0x7FFF);
                let is_near = step < ONE;
                let is_far = step >= ONE << last && !is_near;
                let doubled = (step / ONE).max(1).ilog2() as i32;
                let size = doubled.min(last);
                self.fraction[b][i] = if is_far && !detail && !sharpen {
                    255
                } else if is_near && sharpen {
                    (step << 3) - 256
                } else if is_near && !detail {
                    0
                } else {
                    step << 3 >> doubled & 255
                };
                // The tile with the details comes before the largest size.
                let first = size + i32::from(detail && !is_near);
                let has_next = !is_far && (!is_near || detail || sharpen);
                self.tiles[0][b][i] = first;
                self.tiles[1][b][i] = first + i32::from(has_next);
            }
        }
    }

    /// The finished coordinates of the pixels to the right.
    pub fn next_pixel(&self, modes: &Modes, blocks: usize) -> [Wide; 2] {
        let [s, t, w] = &self.neighbours[0];
        let mut place = [*s, *t];
        if modes.perspective {
            for b in 0..blocks {
                [place[0][b], place[1][b]] = perspective::<LARGEST>([&s[b], &t[b]], &w[b]);
            }
        }
        place
    }
}
