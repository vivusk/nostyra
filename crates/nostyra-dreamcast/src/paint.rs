//! The colours of a triangle: corners, texture, and how both come together.

// Loops over the lanes of several arrays read better with a number.
#![allow(clippy::needless_range_loop)]

use std::sync::{Arc, OnceLock};

use crate::bump::Light;
use crate::face::{Face, Inside, Plane, Steps, LANES};
use crate::fog::{Fog, Kind};
use crate::pvr::{reg, Registers};
use crate::scene::Scene;
use crate::texture::{is_bump_map, Key, Level, Source, Texture};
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
    /// Something in it depends on how far away it is.
    needs_distance: bool,
    texture: Option<Arc<OnceLock<Texture>>>,
    place: [Plane; 2],
    /// For textures that are bump maps.
    light: Option<Light>,
    fog: Fog,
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
        // Its size, and what happens at the border.
        let mode = mode & 0x7_803F;
        let place = (control ^ (mode | mode >> 9) << 5).wrapping_mul(0x9E37_79B9) >> 24;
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
/// have the same colour. `scales` are 256ths.
fn color_planes(
    face: &Face,
    colors: [u32; 3],
    depths: [f32; 3],
    scales: [u16; 4],
) -> Option<[Plane; 4]> {
    if colors[0] == colors[1] && colors[1] == colors[2] {
        return None;
    }
    Some([0, 1, 2, 3].map(|channel| {
        let (at, scale) = (24 - 8 * channel, f32::from(scales[channel]) / 256.0);
        let value = |i: usize| (colors[i] >> at & 0xFF) as f32 * scale * depths[i];
        face.frame.plane([value(0), value(1), value(2)])
    }))
}

impl Paint {
    /// `is_inside` is for the dots inside of a volume.
    pub fn new(face: &Face, is_inside: bool, scene: &Scene, shelf: &mut Shelf) -> Self {
        let inside = if is_inside { face.inside } else { Inside::Same };
        let [first, mode, control] = face.words;
        let (mode, control, skip) = match inside {
            Inside::Own(at, skip) => (word(&scene.vram, at), word(&scene.vram, at + 4), skip),
            _ => (mode, control, 0),
        };
        let read =
            |corner: usize, i: u32| word(&scene.vram, face.corners[corner] + 12 + (skip + i) * 4);
        let all = |i: u32| [0, 1, 2].map(|corner| read(corner, i));
        let scale = match inside {
            Inside::Darker => scene.registers.get(reg::SHADOW) as u16 & 0xFF,
            _ => 256,
        };
        let scales = [256, scale, scale, scale];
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
            fog: Fog::new(mode, has_offset, &scene.registers, scene.has_fog_table),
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
            let mut same = channels(colors[0]);
            for (channel, scale) in same.iter_mut().zip(scales) {
                *channel = channel.map(|color| ((u32::from(color) * u32::from(scale)) >> 8) as u16);
            }
            (same, color_planes(face, colors, depths, scales))
        };
        (paint.base, paint.base_planes) = prepare(all(next));
        if has_offset {
            (paint.offset, paint.offset_planes) = prepare(all(next + 1));
        }
        if has_texture && is_bump_map(control) {
            // Such a triangle has its light there. The last corner counts, and shadows change
            // it, on the chip too.
            let mut light = channels(if has_offset { read(2, next + 1) } else { 0 });
            for (channel, scale) in light.iter_mut().zip(scales) {
                channel[0] = ((u32::from(channel[0]) * u32::from(scale)) >> 8) as u16;
            }
            let light = light
                .iter()
                .fold(0, |all, channel| all << 8 | u32::from(channel[0]));
            paint.light = Some(Light::new(light));
            paint.has_offset = false;
        }
        paint.needs_distance = has_texture || paint.base_planes.is_some();
        // Alpha of the corners may not count.
        if mode >> 20 & 1 == 0 {
            paint.base[0] = [255; LANES];
        }
        paint
    }

    /// The colours of a group of dots, also of those that are not inside.
    ///
    /// Everything here is written as loops over the lanes: compilers turn those into vector
    /// instructions on every platform, but not closures over arrays.
    #[inline(always)]
    pub fn colors(&self, block: usize, steps: &Steps, registers: &Registers) -> Colors {
        let mut colors = self.colors_without_fog(block, steps);
        if self.fog.is_needed() {
            self.add_fog(block, steps, registers, &mut colors);
        }
        if self.is_between_levels() {
            self.weigh(block, steps, &mut colors);
        }
        colors
    }

    /// The program draws the triangle twice, with one of two sizes of the texture each time.
    #[inline(always)]
    fn is_between_levels(&self) -> bool {
        self.mode >> 14 & 1 != 0 && self.has_levels()
    }

    fn has_levels(&self) -> bool {
        let texture = self.texture.as_ref().and_then(|texture| texture.get());
        texture.is_some_and(|texture| texture.levels.len() > 1)
    }

    /// Leaves as much of the colours as the size that they come from counts. The chip does it
    /// at the very end, so that both together have the right fog too.
    #[inline(never)]
    fn weigh(&self, block: usize, steps: &Steps, colors: &mut Colors) {
        let texels = self.texels_per_dot(block, steps);
        // How far it is to the next power of two. Computers do not agree on the bits of what is
        // no number.
        let part = if texels >= 1.0 {
            (texels.to_bits() >> 15 & 0xFF) as u16
        } else {
            0
        };
        let is_second = self.mode >> 13 & 1 != 0;
        let weight = if is_second { part } else { 255 - part };
        for color in colors.as_flattened_mut() {
            *color = times(*color, weight);
        }
    }

    #[inline(never)]
    fn add_fog(&self, block: usize, steps: &Steps, registers: &Registers, colors: &mut Colors) {
        let depth = self.depth.lanes(block, steps);
        let mut corners = self.offset[0];
        if let (Kind::Corners, Some(planes)) = (self.fog.kind, &self.offset_planes) {
            let mut distance = [0.0; LANES];
            for lane in 0..LANES {
                distance[lane] = 1.0 / depth[lane];
            }
            interpolate(&planes[0].lanes(block, steps), &distance, &mut corners);
        }
        self.fog.apply(registers, &depth, &corners, colors);
    }

    #[inline(always)]
    fn colors_without_fog(&self, block: usize, steps: &Steps) -> Colors {
        let mut distance = [0.0; LANES];
        if self.needs_distance {
            let depth = self.depth.lanes(block, steps);
            for lane in 0..LANES {
                distance[lane] = 1.0 / depth[lane];
            }
        }
        let mut base = self.base;
        if let Some(planes) = &self.base_planes {
            // Alpha stays as it is if it does not count.
            let first = usize::from(self.mode >> 20 & 1 == 0);
            for channel in first..4 {
                interpolate(
                    &planes[channel].lanes(block, steps),
                    &distance,
                    &mut base[channel],
                );
            }
        }
        let Some(texture) = self.texture.as_ref().and_then(|texture| texture.get()) else {
            return base;
        };
        let mut colors = self.texels(texture, block, steps, &distance);
        self.combine(&base, &mut colors);
        if self.has_offset {
            self.add_offset(block, steps, &distance, &mut colors);
        }
        colors
    }

    fn add_offset(
        &self,
        block: usize,
        steps: &Steps,
        distance: &[f32; LANES],
        colors: &mut Colors,
    ) {
        let mut offset = self.offset;
        if let Some(planes) = &self.offset_planes {
            for channel in 1..4 {
                interpolate(
                    &planes[channel].lanes(block, steps),
                    distance,
                    &mut offset[channel],
                );
            }
        }
        for channel in 1..4 {
            for lane in 0..LANES {
                let sum = colors[channel][lane] + offset[channel][lane];
                colors[channel][lane] = sum.min(255);
            }
        }
    }

    /// Puts the texture and the colours of the corners together.
    #[inline(always)]
    fn combine(&self, base: &Colors, colors: &mut Colors) {
        if self.mode >> 19 & 1 != 0 {
            colors[0] = [255; LANES];
        }
        match self.mode >> 6 & 3 {
            0 => {}
            2 => {
                let mut under = *base;
                over(colors, &mut under, &[u16::MAX; LANES]);
                *colors = under;
                colors[0] = base[0];
            }
            how => {
                let alpha = colors[0];
                multiply(colors, base);
                if how == 1 {
                    colors[0] = alpha;
                }
            }
        }
    }

    #[inline(always)]
    fn texels(
        &self,
        texture: &Texture,
        block: usize,
        steps: &Steps,
        distance: &[f32; LANES],
    ) -> Colors {
        let number = if texture.levels.len() > 1 {
            self.level(texture, block, steps)
        } else {
            0
        };
        let level = &texture.levels[number as usize];
        let places = [0, 1].map(|axis| self.place[axis].lanes(block, steps));
        // Without smaller sizes, there is nothing between them.
        let is_mixed = match self.mode >> 13 & 3 {
            0 => false,
            1 => true,
            _ => texture.levels.len() > 1,
        };
        let mut spots = Spots::default();
        // Between two texels, their middles count.
        let half = if is_mixed { 128 } else { 0 };
        spots.find(&places, distance, level, number, half);
        let mut colors = [[0; LANES]; 4];
        let mut corners = [[0; LANES]; 4];
        if !is_mixed {
            for lane in 0..LANES {
                corners[0][lane] = texture.texels[spots.at[lane] as usize];
            }
            if let Some(light) = self.light {
                shine(light, &mut corners);
            }
            unpack(&corners[0], &mut colors);
            return colors;
        }
        for lane in 0..LANES {
            let square = &texture.texels[spots.at[lane] as usize..][..level.stride + 2];
            corners[0][lane] = square[0];
            corners[1][lane] = square[1];
            corners[2][lane] = square[level.stride];
            corners[3][lane] = square[level.stride + 1];
        }
        if let Some(light) = self.light {
            shine(light, &mut corners);
        }
        mix(&corners, &spots.parts, &mut colors);
        colors
    }

    /// Which of the smaller pictures fits: one for the whole group.
    #[inline(always)]
    fn level(&self, texture: &Texture, block: usize, steps: &Steps) -> u32 {
        let texels = self.texels_per_dot(block, steps);
        let exponent = (texels.to_bits() >> 23 & 0xFF) as i32 - 127;
        // The second one of two sizes is the next smaller one.
        let is_second = self.mode >> 13 & 3 == 3 && exponent >= 0;
        let last = texture.levels.len() as i32 - 1;
        (exponent.clamp(0, last) + i32::from(is_second)).min(last) as u32
    }

    /// How many texels lie between two dots, in the middle of a group. Section 3.4.7.1 of the
    /// manual.
    #[inline(always)]
    fn texels_per_dot(&self, block: usize, steps: &Steps) -> f32 {
        let distance = 1.0 / self.depth.lanes(block, steps)[LANES / 2];
        // The squares of both ways, across and down the screen.
        let mut ways = [0.0_f32; 2];
        for plane in &self.place {
            let here = plane.lanes(block, steps)[LANES / 2] * distance;
            let right = (plane.right - here * self.depth.right) * distance;
            let down = (plane.down - here * self.depth.down) * distance;
            ways[0] += right * right;
            ways[1] += down * down;
        }
        let widest = if ways[1] > ways[0] { ways[1] } else { ways[0] };
        // Adjusted by the program in quarters.
        let adjust = (self.mode >> 8 & 15).max(1) as f32 / 4.0;
        widest.sqrt() * adjust / 256.0
    }
}

/// Turns the angles of a bump map into colours.
#[inline(never)]
fn shine(light: Light, corners: &mut [[u32; LANES]; 4]) {
    for texel in corners.as_flattened_mut() {
        *texel = light.shine(*texel);
    }
}

#[inline(always)]
fn interpolate(values: &[f32; LANES], distance: &[f32; LANES], channel: &mut [u16; LANES]) {
    for lane in 0..LANES {
        let color = values[lane] * distance[lane] + 0.5;
        let color = if color > 0.0 { color } else { 0.0 };
        let color = if color < 255.0 { color } else { 255.0 };
        channel[lane] = color as i32 as u16;
    }
}

/// Where the texels of a group are.
///
/// Compilers find vector instructions for loops over the lanes only if these end in memory. That
/// is why this and [`mix`] are functions of their own that fill arrays.
#[derive(Default)]
struct Spots {
    /// The nearest one. It is always inside of the level or its border.
    at: [u32; LANES],
    /// How far away from its middle, in 256ths, across and down.
    parts: [[u32; LANES]; 2],
}

impl Spots {
    #[inline(never)]
    fn find(
        &mut self,
        places: &[[f32; LANES]; 2],
        distance: &[f32; LANES],
        level: &Level,
        number: u32,
        half: i32,
    ) {
        let mut texels = [[0_i32; LANES]; 2];
        for axis in 0..2 {
            let mut place = [0_i32; LANES];
            for lane in 0..LANES {
                place[lane] = (places[axis][lane] * distance[lane]) as i32;
            }
            for lane in 0..LANES {
                place[lane] = (place[lane] >> number).wrapping_sub(half);
                self.parts[axis][lane] = place[lane] as u32 & 255;
                place[lane] >>= 8;
            }
            let last = level.last[axis];
            if level.stops[axis] {
                for lane in 0..LANES {
                    texels[axis][lane] = place[lane].max(-1).min(last) + 1;
                }
            } else {
                for lane in 0..LANES {
                    texels[axis][lane] = (place[lane] & last) + 1;
                }
            }
        }
        let (first, stride) = (level.first as u32, level.stride as u32);
        for lane in 0..LANES {
            self.at[lane] = first + texels[1][lane] as u32 * stride + texels[0][lane] as u32;
        }
    }
}

/// Mixes four texels.
#[inline(never)]
fn mix(corners: &[[u32; LANES]; 4], parts: &[[u32; LANES]; 2], mixed: &mut Colors) {
    let (mut even, mut odd) = ([0; LANES], [0; LANES]);
    for lane in 0..LANES {
        let (x, y) = (parts[0][lane], parts[1][lane]);
        let both = (x * y) >> 8;
        // They add up to 256, so that two channels fit into one word.
        let weights = [256 + both - x - y, x - both, y - both, both];
        for i in 0..4 {
            even[lane] += (corners[i][lane] & 0x00FF_00FF) * weights[i];
            odd[lane] += (corners[i][lane] >> 8 & 0x00FF_00FF) * weights[i];
        }
    }
    let mut texels = [0; LANES];
    for lane in 0..LANES {
        texels[lane] = even[lane] >> 8 & 0x00FF_00FF | odd[lane] & 0xFF00_FF00;
    }
    unpack(&texels, mixed);
}

#[inline(always)]
fn unpack(texels: &[u32; LANES], colors: &mut Colors) {
    for (channel, colors) in colors.iter_mut().enumerate() {
        for lane in 0..LANES {
            colors[lane] = (texels[lane] >> (24 - 8 * channel)) as u16 & 0xFF;
        }
    }
}

// All channels in one row: with 32 numbers, compilers see that they are to take eight dots at
// once, and not the four channels of a dot.
const FLAT: usize = 4 * LANES;

#[inline(always)]
fn flat(colors: &Colors) -> &[u16; FLAT] {
    // The length is always right.
    colors.as_flattened().first_chunk().unwrap_or(&[0; FLAT])
}

#[inline(never)]
fn multiply(colors: &mut Colors, by: &Colors) {
    let by = flat(by);
    for (color, by) in colors.as_flattened_mut().iter_mut().zip(by) {
        *color = times(*color, *by);
    }
}

/// Puts colours over others by their alpha, where `mask` is all ones.
#[inline(never)]
fn over(colors: &Colors, under: &mut Colors, mask: &[u16; LANES]) {
    let (alpha, mask) = ([colors[0]; 4], [*mask; 4]);
    let (colors, alpha, mask) = (flat(colors), flat(&alpha), flat(&mask));
    let under = under.as_flattened_mut();
    for i in 0..FLAT {
        let old = under[i];
        let sum = times(colors[i], alpha[i]) + times(old, 255 - alpha[i]);
        under[i] = sum & mask[i] | old & !mask[i];
    }
}

/// Puts colours over those that are there, where `mask` is all ones.
#[inline(always)]
pub fn blend(mode: u32, colors: &Colors, under: &mut Colors, mask: &[u16; LANES]) {
    let (over_how, under_how) = (mode >> 29, mode >> 26 & 7);
    // The usual one gets a loop of its own.
    if (over_how, under_how) == (4, 5) {
        return over(colors, under, mask);
    }
    let old = *under;
    let over_factor = factor(over_how, &old, colors, &old);
    let under_factor = factor(under_how, colors, colors, &old);
    blend_by(colors, &over_factor, under, &under_factor, mask);
}

#[inline(never)]
fn blend_by(
    colors: &Colors,
    over: &Colors,
    under: &mut Colors,
    under_factor: &Colors,
    mask: &[u16; LANES],
) {
    let mask = [*mask; 4];
    let (colors, over, mask) = (flat(colors), flat(over), flat(&mask));
    let (under, under_factor) = (under.as_flattened_mut(), flat(under_factor));
    for i in 0..FLAT {
        let old = under[i];
        let sum = times(colors[i], over[i]) + times(old, under_factor[i]);
        under[i] = sum.min(255) & mask[i] | old & !mask[i];
    }
}

/// How much of a colour counts: nothing, as much as the other one has, or its alpha; or what
/// is missing there.
#[inline(always)]
fn factor(how: u32, other: &Colors, colors: &Colors, old: &Colors) -> Colors {
    let mut part = match how & 6 {
        0 => [[0; LANES]; 4],
        2 => *other,
        4 => [colors[0]; 4],
        _ => [old[0]; 4],
    };
    if how & 1 != 0 {
        for part in part.as_flattened_mut() {
            *part = 255 - *part;
        }
    }
    part
}
