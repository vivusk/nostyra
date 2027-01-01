//! The colours of a triangle: corners, texture, and how both come together.

use std::sync::{Arc, OnceLock};

use crate::bump::Light;
use crate::face::{Face, Inside, Plane, LANES};
use crate::fog::{Fog, Kind};
use crate::lanes::{bytes_of, mix, Halves, Reals, Words};
use crate::pvr::{reg, Registers};
use crate::scene::Scene;
use crate::texture::{is_bump_map, Key, Level, Source, Texture};
use crate::vram::word;

/// Alpha, red, green and blue of a group of dots.
pub type Colors = [Halves; 4];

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
pub fn times(a: Halves, b: Halves) -> Halves {
    let product = a.wrapping_mul(b) + Halves::all(128);
    (product + product.upper_bytes()).upper_bytes()
}

fn channels(color: u32) -> [u32; 4] {
    color.to_be_bytes().map(u32::from)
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
            let mut same = [Halves::default(); 4];
            for ((same, color), scale) in same.iter_mut().zip(channels(colors[0])).zip(scales) {
                *same = Halves::all(((color * u32::from(scale)) >> 8) as u16);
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
                *channel = (*channel * u32::from(scale)) >> 8;
            }
            let light = light.iter().fold(0, |all, channel| all << 8 | channel);
            paint.light = Some(Light::new(light));
            paint.has_offset = false;
        }
        paint.needs_distance = has_texture || paint.base_planes.is_some();
        // Alpha of the corners may not count.
        if mode >> 20 & 1 == 0 {
            paint.base[0] = Halves::all(255);
        }
        paint
    }

    /// The colours of a group of dots, also of those that are not inside.
    #[inline(always)]
    pub fn colors(&self, block: usize, registers: &Registers) -> Colors {
        let mut colors = self.colors_without_fog(block);
        if self.fog.is_needed() {
            self.add_fog(block, registers, &mut colors);
        }
        if self.is_between_levels() {
            self.weigh(block, &mut colors);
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
    fn weigh(&self, block: usize, colors: &mut Colors) {
        let texels = self.texels_per_dot(block);
        // How far it is to the next power of two. Computers do not agree on the bits of what is
        // no number.
        let part = if texels >= 1.0 {
            (texels.to_bits() >> 15 & 0xFF) as u16
        } else {
            0
        };
        let is_second = self.mode >> 13 & 1 != 0;
        let weight = Halves::all(if is_second { part } else { 255 - part });
        for color in colors {
            *color = times(*color, weight);
        }
    }

    #[inline(never)]
    fn add_fog(&self, block: usize, registers: &Registers, colors: &mut Colors) {
        let depth = self.depth.lanes(block);
        let mut corners = self.offset[0];
        if let (Kind::Corners, Some(planes)) = (self.fog.kind, &self.offset_planes) {
            corners = interpolate(planes[0].lanes(block), depth.one_over());
        }
        self.fog.apply(registers, depth, corners, colors);
    }

    #[inline(always)]
    fn colors_without_fog(&self, block: usize) -> Colors {
        let mut distance = Reals::all(0.0);
        if self.needs_distance {
            distance = self.depth.lanes(block).one_over();
        }
        let mut base = self.base;
        if let Some(planes) = &self.base_planes {
            let of = |channel: usize| interpolate(planes[channel].lanes(block), distance);
            // Alpha stays as it is if it does not count.
            let alpha = if self.mode >> 20 & 1 != 0 {
                of(0)
            } else {
                base[0]
            };
            base = [alpha, of(1), of(2), of(3)];
        }
        let Some(texture) = self.texture.as_ref().and_then(|texture| texture.get()) else {
            return base;
        };
        let mut colors = self.texels(texture, block, distance);
        self.combine(&base, &mut colors);
        if self.has_offset {
            self.add_offset(block, distance, &mut colors);
        }
        colors
    }

    #[inline(always)]
    fn add_offset(&self, block: usize, distance: Reals, colors: &mut Colors) {
        let mut offset = self.offset;
        if let Some(planes) = &self.offset_planes {
            let of = |channel: usize| interpolate(planes[channel].lanes(block), distance);
            offset = [offset[0], of(1), of(2), of(3)];
        }
        let sum = |channel: usize| {
            let sum = colors[channel] + offset[channel];
            sum.at_most(Halves::all(255))
        };
        *colors = [colors[0], sum(1), sum(2), sum(3)];
    }

    /// Puts the texture and the colours of the corners together.
    #[inline(always)]
    fn combine(&self, base: &Colors, colors: &mut Colors) {
        if self.mode >> 19 & 1 != 0 {
            colors[0] = Halves::all(255);
        }
        match self.mode >> 6 & 3 {
            0 => {}
            2 => {
                *colors = over(colors, base);
                colors[0] = base[0];
            }
            how => {
                let product = [0, 1, 2, 3].map(|channel| times(colors[channel], base[channel]));
                // Alpha is that of the texture, or the product too.
                let alpha = if how == 1 { colors[0] } else { product[0] };
                *colors = [alpha, product[1], product[2], product[3]];
            }
        }
    }

    #[inline(always)]
    fn texels(&self, texture: &Texture, block: usize, distance: Reals) -> Colors {
        let number = if texture.levels.len() > 1 {
            self.level(texture, block)
        } else {
            0
        };
        let level = &texture.levels[number as usize];
        // Without smaller sizes, there is nothing between them.
        let is_mixed = match self.mode >> 13 & 3 {
            0 => false,
            1 => true,
            _ => texture.levels.len() > 1,
        };
        // Between two texels, their middles count.
        let half = Words::all(if is_mixed { 128 } else { 0 });
        let places = [0, 1].map(|axis| {
            let place = (self.place[axis].lanes(block) * distance).whole();
            place.shifted_down(number) - half
        });
        let at = spots(places, level);
        if !is_mixed {
            let mut texels = at.map(|at| texture.texels[at as usize]);
            if let Some(light) = self.light {
                shine(light, &mut texels);
            }
            return bytes_of(Words::new(texels));
        }
        // Each texel together with its right neighbour.
        let (mut above, mut below) = ([0; LANES], [0; LANES]);
        for lane in 0..LANES {
            let square = &texture.texels[at[lane] as usize..][..level.stride + 2];
            let pair = |at: usize| u64::from(square[at]) | u64::from(square[at + 1]) << 32;
            (above[lane], below[lane]) = (pair(0), pair(level.stride));
        }
        let [(a, b), (c, d)] = [above, below].map(|[a, b, c, d, e, f, g, h]| {
            Words::pairs([a, b, c, d]).unwoven(Words::pairs([e, f, g, h]))
        });
        let mut corners = [a, b, c, d];
        if let Some(light) = self.light {
            corners = corners.map(|corner| {
                let mut texels = corner.array();
                shine(light, &mut texels);
                Words::new(texels)
            });
        }
        // How far away they are from the texel's middle, in 256ths.
        mix(corners, places.map(|place| place & Words::all(255)))
    }

    /// Which of the smaller pictures fits: one for the whole group.
    #[inline(always)]
    fn level(&self, texture: &Texture, block: usize) -> u32 {
        let texels = self.texels_per_dot(block);
        let exponent = (texels.to_bits() >> 23 & 0xFF) as i32 - 127;
        // The second one of two sizes is the next smaller one.
        let is_second = self.mode >> 13 & 3 == 3 && exponent >= 0;
        let last = texture.levels.len() as i32 - 1;
        (exponent.clamp(0, last) + i32::from(is_second)).min(last) as u32
    }

    /// How many texels lie between two dots, in the middle of a group. Section 3.4.7.1 of the
    /// manual.
    #[inline(always)]
    fn texels_per_dot(&self, block: usize) -> f32 {
        let distance = 1.0 / self.depth.middle(block);
        // The squares of both ways, across and down the screen.
        let mut ways = [0.0_f32; 2];
        for plane in &self.place {
            let here = plane.middle(block) * distance;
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
fn shine(light: Light, texels: &mut [u32; LANES]) {
    for texel in texels {
        *texel = light.shine(*texel);
    }
}

#[inline(always)]
fn interpolate(values: Reals, distance: Reals) -> Halves {
    (values * distance + Reals::all(0.5))
        .whole()
        .at_least(Words::all(0))
        .at_most(Words::all(255))
        .halves()
}

/// Where the texels of a group are, for places in 256ths of a texel: always inside of the level
/// or its border.
#[inline(always)]
fn spots(places: [Words; 2], level: &Level) -> [u32; LANES] {
    let one = Words::all(1);
    let [x, y] = [0, 1].map(|axis| {
        let (place, last) = (places[axis].shifted_down(8), Words::all(level.last[axis]));
        if level.stops[axis] {
            place.at_least(Words::all(-1)).at_most(last) + one
        } else {
            (place & last) + one
        }
    });
    let (first, stride) = (level.first as i32, level.stride as i32);
    (Words::all(first) + y.times_small(Words::all(stride)) + x).array()
}

/// Colours over others, by their alpha.
#[inline(always)]
fn over(colors: &Colors, under: &Colors) -> Colors {
    let rest = Halves::all(255) - colors[0];
    [0, 1, 2, 3].map(|channel| times(colors[channel], colors[0]) + times(under[channel], rest))
}

/// Puts colours over those that are there, where `mask` is set.
#[inline(always)]
pub fn blend(mode: u32, colors: &Colors, under: &mut Colors, mask: Halves) {
    let (over_how, under_how) = (mode >> 29, mode >> 26 & 7);
    // The usual one gets a way of its own.
    let sums = if (over_how, under_how) == (4, 5) {
        over(colors, under)
    } else {
        blend_by(over_how, under_how, colors, under)
    };
    put(&sums, under, mask);
}

/// Replaces colours where `mask` is set.
#[inline(always)]
pub fn put(colors: &Colors, under: &mut Colors, mask: Halves) {
    for (under, new) in under.iter_mut().zip(colors) {
        *under = under.replaced(*new, mask);
    }
}

#[inline(never)]
fn blend_by(over_how: u32, under_how: u32, colors: &Colors, under: &Colors) -> Colors {
    let over_factor = factor(over_how, under, colors, under);
    let under_factor = factor(under_how, colors, colors, under);
    [0, 1, 2, 3].map(|channel| {
        let sum = times(colors[channel], over_factor[channel])
            + times(under[channel], under_factor[channel]);
        sum.at_most(Halves::all(255))
    })
}

/// How much of a colour counts: nothing, as much as the other one has, or its alpha; or what
/// is missing there.
#[inline(always)]
fn factor(how: u32, other: &Colors, colors: &Colors, under: &Colors) -> Colors {
    let part = match how & 6 {
        0 => [Halves::all(0); 4],
        2 => *other,
        4 => [colors[0]; 4],
        _ => [under[0]; 4],
    };
    if how & 1 != 0 {
        part.map(|part| Halves::all(255) - part)
    } else {
        part
    }
}
