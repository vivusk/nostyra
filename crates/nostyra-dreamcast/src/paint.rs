//! The colours of a triangle: corners, texture, and how both come together.

use std::sync::{Arc, OnceLock};

use crate::face::{Face, Plane, LANES};
use crate::scene::Scene;
use crate::texture::{Key, Source, Texture};
use crate::vram::word;

/// Alpha, red, green and blue of a group of dots.
pub type Colors = [[u16; LANES]; 4];

/// Prepared from a [`Face`] once a dot of it is seen.
#[derive(Default)]
pub struct Paint {
    depth: Plane,
    /// The colour of all dots, or what changes with the place.
    base: Colors,
    base_planes: Option<[Plane; 4]>,
    /// What is added at the end. Its alpha is for fog.
    offset: Colors,
    offset_planes: Option<[Plane; 4]>,
    has_offset: bool,
    texture: Option<Arc<OnceLock<Texture>>>,
    place: [Plane; 2],
    /// The colour word.
    pub mode: u32,
}

/// Textures of the current picture, for one thread.
pub struct Shelf {
    slots: Vec<Option<Slot>>,
}

struct Slot {
    mode: u32,
    control: u32,
    texture: Arc<OnceLock<Texture>>,
}

impl Shelf {
    pub fn new() -> Self {
        Self {
            slots: (0..256).map(|_| None).collect(),
        }
    }

    pub fn clear(&mut self) {
        self.slots.fill_with(|| None);
    }

    fn get(&mut self, scene: &Scene, mode: u32, control: u32) -> Arc<OnceLock<Texture>> {
        let mode = mode & 63;
        let place = (control ^ mode << 5).wrapping_mul(0x9E37_79B9) >> 24;
        let slot = &mut self.slots[place as usize];
        match slot {
            Some(slot) if slot.mode == mode && slot.control == control => Arc::clone(&slot.texture),
            _ => {
                let source = Source {
                    vram: &scene.vram,
                    registers: &scene.registers,
                    palettes: &scene.palettes,
                    changed_at: &|from, to| scene.changed_at(from, to),
                    now: scene.time,
                };
                let key = Key::new(mode, control, &source);
                let texture = scene.textures.get(key, &source);
                *slot = Some(Slot {
                    mode,
                    control,
                    texture: Arc::clone(&texture),
                });
                texture
            }
        }
    }
}

/// `a * b / 255`, rounded.
#[inline(always)]
pub fn times(a: u16, b: u16) -> u16 {
    let product = a * b + 128;
    (product + (product >> 8)) >> 8
}

fn channels(color: u32) -> Colors {
    [24, 16, 8, 0].map(|at| [(color >> at & 0xFF) as u16; LANES])
}

/// The planes of four channels, already divided by the distance; or `None` if all corners
/// have the same colour.
fn color_planes(face: &Face, colors: [u32; 3], depths: [f32; 3]) -> Option<[Plane; 4]> {
    if colors[0] == colors[1] && colors[1] == colors[2] {
        return None;
    }
    Some([24, 16, 8, 0].map(|at| {
        let value = |i: usize| (colors[i] >> at & 0xFF) as f32 * depths[i];
        face.frame.plane([value(0), value(1), value(2)])
    }))
}

impl Paint {
    pub fn new(face: &Face, scene: &Scene, shelf: &mut Shelf) -> Self {
        let read = |corner: usize, i: u32| word(&scene.vram, face.corners[corner] + 12 + i * 4);
        let all = |i: u32| [0, 1, 2].map(|corner| read(corner, i));
        let [first, mode, control] = face.words;
        let has_texture = first >> 25 & 1 != 0;
        let has_offset = first >> 24 & 1 != 0 && has_texture;
        let has_short_place = first >> 22 & 1 != 0;
        let is_smooth = first >> 23 & 1 != 0;
        let depths = face
            .corners
            .map(|corner| f32::from_bits(word(&scene.vram, corner + 8)));
        let mut paint = Self {
            depth: face.depth,
            mode,
            has_offset,
            ..Self::default()
        };
        let mut next = 0;
        if has_texture {
            let (u, v) = if has_short_place {
                next = 1;
                let both = all(0);
                (both.map(|uv| uv & 0xFFFF_0000), both.map(|uv| uv << 16))
            } else {
                next = 2;
                (all(0), all(1))
            };
            let texture = shelf.get(scene, mode, control);
            if let Some(texture) = texture.get() {
                let sizes = [texture.wide_bits, texture.high_bits];
                paint.place = [(u, sizes[0]), (v, sizes[1])].map(|(place, bits)| {
                    // In 256ths of a texel.
                    let scale = (256_u32 << bits) as f32;
                    let value = |i: usize| f32::from_bits(place[i]) * scale * depths[i];
                    face.frame.plane([value(0), value(1), value(2)])
                });
            }
            paint.texture = Some(texture);
        }
        let prepare = |colors: [u32; 3]| {
            // Without smooth colours, the last corner counts.
            let colors = if is_smooth { colors } else { [colors[2]; 3] };
            (channels(colors[0]), color_planes(face, colors, depths))
        };
        (paint.base, paint.base_planes) = prepare(all(next));
        if has_offset {
            (paint.offset, paint.offset_planes) = prepare(all(next + 1));
        }
        // Alpha of the corners may not count.
        if mode >> 20 & 1 == 0 {
            paint.base[0] = [255; LANES];
        }
        paint
    }

    /// The colours of a group of dots, also of those that are not inside.
    #[inline(always)]
    pub fn colors(&self, block: usize) -> Colors {
        let needs_distance =
            self.texture.is_some() || self.base_planes.is_some() || self.offset_planes.is_some();
        let distance = if needs_distance {
            self.depth.lanes(block).map(|depth| 1.0 / depth)
        } else {
            [0.0; LANES]
        };
        let mut base = self.base;
        if let Some(planes) = &self.base_planes {
            // Alpha stays as it is if it does not count.
            let first = usize::from(self.mode >> 20 & 1 == 0);
            for (channel, plane) in base.iter_mut().zip(planes).skip(first) {
                *channel = interpolate(plane, block, &distance);
            }
        }
        let Some(texture) = self.texture.as_ref().and_then(|texture| texture.get()) else {
            return base;
        };
        let texels = self.texels(texture, block, &distance);
        let mut colors = self.combine(&base, &texels);
        if self.has_offset {
            let mut offset = self.offset;
            if let Some(planes) = &self.offset_planes {
                for (channel, plane) in offset.iter_mut().zip(planes).skip(1) {
                    *channel = interpolate(plane, block, &distance);
                }
            }
            for (color, offset) in colors.iter_mut().zip(&offset).skip(1) {
                for (color, offset) in color.iter_mut().zip(offset) {
                    *color = (*color + offset).min(255);
                }
            }
        }
        colors
    }

    #[inline(always)]
    fn combine(&self, base: &Colors, texels: &[u32; LANES]) -> Colors {
        let mut texel = [24, 16, 8, 0].map(|at| texels.map(|texel| (texel >> at) as u16 & 0xFF));
        if self.mode >> 19 & 1 != 0 {
            texel[0] = [255; LANES];
        }
        let product = |a: &[u16; LANES], b: &[u16; LANES]| -> [u16; LANES] {
            std::array::from_fn(|lane| times(a[lane], b[lane]))
        };
        match self.mode >> 6 & 3 {
            0 => texel,
            2 => {
                let mut mixed = [base[0]; 4];
                for i in 1..4 {
                    mixed[i] = std::array::from_fn(|lane| {
                        let alpha = texel[0][lane];
                        times(texel[i][lane], alpha) + times(base[i][lane], 255 - alpha)
                    });
                }
                mixed
            }
            how => [
                if how == 1 {
                    texel[0]
                } else {
                    product(&texel[0], &base[0])
                },
                product(&texel[1], &base[1]),
                product(&texel[2], &base[2]),
                product(&texel[3], &base[3]),
            ],
        }
    }

    #[inline(always)]
    fn texels(&self, texture: &Texture, block: usize, distance: &[f32; LANES]) -> [u32; LANES] {
        let mut place = [[0; LANES]; 2];
        for (place, plane) in place.iter_mut().zip(&self.place) {
            let lanes = plane.lanes(block);
            for lane in 0..LANES {
                place[lane] = (lanes[lane] * distance[lane]) as i32;
            }
        }
        let level = if texture.levels.len() > 1 {
            self.level(texture, block, distance)
        } else {
            0
        };
        if level > 0 {
            place = place.map(|axis| axis.map(|value| value >> level));
        }
        let first = texture.levels[level as usize] as usize;
        let (wide_bits, high_bits) = (
            texture.wide_bits.saturating_sub(level),
            texture.high_bits.saturating_sub(level),
        );
        let texels = &texture.texels[first..][..1 << (wide_bits + high_bits)];
        let is_smooth = self.mode >> 13 & 3 != 0;
        let bits = [wide_bits, high_bits];
        let around = |axis: usize, texel: [i32; LANES]| {
            // Flipping and stopping at the border, for this axis.
            let flips = self.mode >> (18 - axis) & 1 != 0;
            let stops = self.mode >> (16 - axis) & 1 != 0;
            let mask = (1 << bits[axis]) - 1;
            if stops {
                texel.map(|texel: i32| texel.max(0).min(mask))
            } else if flips {
                texel.map(|texel| (texel ^ -(texel >> bits[axis] & 1)) & mask)
            } else {
                texel.map(|texel| texel & mask)
            }
        };
        let last = texels.len() - 1;
        let fetch = |x: &[i32; LANES], y: &[i32; LANES]| -> [u32; LANES] {
            std::array::from_fn(|lane| texels[(y[lane] << wide_bits | x[lane]) as usize & last])
        };
        if !is_smooth {
            let [x, y] = [0, 1].map(|axis| around(axis, place[axis].map(|value| value >> 8)));
            return fetch(&x, &y);
        }
        let place = place.map(|axis| axis.map(|value| value.wrapping_sub(128)));
        let [x, y] = [0, 1].map(|axis| around(axis, place[axis].map(|value| value >> 8)));
        let [next_x, next_y] =
            [0, 1].map(|axis| around(axis, place[axis].map(|value| (value >> 8) + 1)));
        let corners = [
            fetch(&x, &y),
            fetch(&next_x, &y),
            fetch(&x, &next_y),
            fetch(&next_x, &next_y),
        ];
        let [right, down] = place.map(|axis| axis.map(|value| value as u32 & 255));
        mix(&corners, &right, &down)
    }

    /// Which of the smaller pictures fits: one for the whole group.
    #[inline(always)]
    fn level(&self, texture: &Texture, block: usize, distance: &[f32; LANES]) -> u32 {
        let middle = distance[LANES / 2];
        let mut widest = 0.0_f32;
        for plane in &self.place {
            let here = plane.lanes(block)[LANES / 2] * middle;
            for (step, depth_step) in [
                (plane.right, self.depth.right),
                (plane.down, self.depth.down),
            ] {
                let change = ((step - here * depth_step) * middle).abs();
                widest = if change > widest { change } else { widest };
            }
        }
        // Adjusted by the program in quarters, then the power of two.
        let adjust = (self.mode >> 8 & 15).max(1) as f32 / 4.0;
        let texels = widest * adjust / 256.0;
        let exponent = (texels.to_bits() >> 23 & 0xFF) as i32 - 127;
        exponent.clamp(0, texture.levels.len() as i32 - 1) as u32
    }
}

#[inline(always)]
fn interpolate(plane: &Plane, block: usize, distance: &[f32; LANES]) -> [u16; LANES] {
    let mut values = plane.lanes(block);
    for (value, distance) in values.iter_mut().zip(distance) {
        let color = *value * distance + 0.5;
        let color = if color > 0.0 { color } else { 0.0 };
        *value = if color < 255.0 { color } else { 255.0 };
    }
    values.map(|value| value as i32 as u16)
}

/// Mixes four texels by the place between them.
#[inline(always)]
fn mix(corners: &[[u32; LANES]; 4], right: &[u32; LANES], down: &[u32; LANES]) -> [u32; LANES] {
    let mut mixed = [0; LANES];
    for lane in 0..LANES {
        let (x, y) = (right[lane], down[lane]);
        let both = (x * y) >> 8;
        // They add up to 256, so that two channels fit into one word.
        let weights = [256 - x - y + both, x - both, y - both, both];
        let (mut even, mut odd) = (0, 0);
        for (corner, weight) in corners.iter().zip(weights) {
            even += (corner[lane] & 0x00FF_00FF) * weight;
            odd += (corner[lane] >> 8 & 0x00FF_00FF) * weight;
        }
        mixed[lane] = even >> 8 & 0x00FF_00FF | odd & 0xFF00_FF00;
    }
    mixed
}

/// Puts colours over those that are there, where `mask` is all ones.
#[inline(always)]
pub fn blend(mode: u32, colors: &Colors, under: &mut Colors, mask: &[u16; LANES]) {
    let (over_how, under_how) = (mode >> 29, mode >> 26 & 7);
    let old = *under;
    let factor = |how: u32, channel: usize, other: &Colors| -> [u16; LANES] {
        let part = match how & 6 {
            0 => [0; LANES],
            2 => other[channel],
            4 => colors[0],
            _ => old[0],
        };
        if how & 1 != 0 {
            part.map(|part| 255 - part)
        } else {
            part
        }
    };
    for channel in 0..4 {
        let over_factor = factor(over_how, channel, &old);
        let under_factor = factor(under_how, channel, colors);
        for lane in 0..LANES {
            let sum = times(colors[channel][lane], over_factor[lane])
                + times(old[channel][lane], under_factor[lane]);
            let sum = sum.min(255);
            under[channel][lane] = sum & mask[lane] | old[channel][lane] & !mask[lane];
        }
    }
}
