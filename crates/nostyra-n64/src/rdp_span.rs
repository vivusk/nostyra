//! From triangles and rectangles to pixels.

use crate::memory::Ram;
use crate::rdp_depth;
use crate::rdp_modes::Cycle;
use crate::rdp_outline::{
    time_to_copy, time_to_draw, time_to_fill, whole_pixels, Edges, Line, RECTANGLE, TRIANGLE,
};
use crate::rdp_pipeline::Pipeline;
use crate::rdp_pixel::{each, Eight, Primitive, BATCH};

/// Numbers that change evenly over a triangle: red, green, blue, alpha, s, t, w, depth.
const VALUES: usize = 8;
const S: usize = 4;
const DEPTH: usize = 7;

#[derive(Clone, Copy, Default)]
struct Plane {
    /// At the long edge in the first line.
    start: i32,
    /// Per pixel, and per line along the long edge.
    across: i32,
    along: i32,
    down: i32,
}

struct Shape {
    edges: Edges,
    planes: [Plane; VALUES],
    /// `across`, as far as it counts for the next pixel.
    steps: [i32; VALUES],
    /// From the top of a line to where the edge says that its values are.
    late: [i32; VALUES],
    has_shade: bool,
}

/// The lowest bits count for the depth only.
fn steps(planes: &[Plane; VALUES]) -> [i32; VALUES] {
    std::array::from_fn(|n| planes[n].across & if n == DEPTH { !0 } else { !31 })
}

/// See `Edges::is_late`: three quarters of a line down the edge, and straight up again.
fn late(edges: &Edges, planes: &[Plane; VALUES]) -> [i32; VALUES] {
    if !edges.is_late() {
        return [0; VALUES];
    }
    std::array::from_fn(|n| {
        let [along, down] = [planes[n].along, planes[n].down].map(|step| step & !0x1FF);
        (along - (along >> 2)).wrapping_sub(down - (down >> 2))
    })
}

/// Eight numbers of 32 bits whose upper halves are in one word and the lower ones in another.
fn join(high: u64, low: u64) -> [i32; 4] {
    std::array::from_fn(|n| {
        let shift = 48 - 16 * n;
        ((high >> shift & 0xFFFF) << 16 | low >> shift & 0xFFFF) as i32
    })
}

impl Pipeline {
    pub(crate) fn triangle(&mut self, code: u32, words: &[u64], ram: &mut Ram) {
        let mut planes = [Plane::default(); VALUES];
        let mut at = 4;
        let (has_shade, has_texture, has_depth) = (code & 4 != 0, code & 2 != 0, code & 1 != 0);
        for (is_there, first) in [(has_shade, 0), (has_texture, S)] {
            if !is_there {
                continue;
            }
            let w = &words[at..at + 8];
            let (start, across) = (join(w[0], w[2]), join(w[1], w[3]));
            let (along, down) = (join(w[4], w[6]), join(w[5], w[7]));
            // The fourth number of a texture is not used, and depth takes its place later.
            for n in 0..4 {
                planes[first + n] = Plane {
                    start: start[n],
                    across: across[n],
                    along: along[n],
                    down: down[n],
                };
            }
            at += 8;
        }
        planes[DEPTH] = Plane::default();
        if has_depth {
            let (a, b) = (words[at], words[at + 1]);
            planes[DEPTH] = Plane {
                start: (a >> 32) as i32,
                across: a as i32,
                along: (b >> 32) as i32,
                down: b as i32,
            };
        }
        let edges = Edges::of_triangle(words);
        let shape = Shape {
            late: late(&edges, &planes),
            edges,
            planes,
            steps: steps(&planes),
            has_shade,
        };
        let primitive = Primitive {
            tile: (words[0] >> 48 & 7) as usize,
            last_size: (words[0] >> 51 & 7) as u32,
            has_texture,
            has_depth,
            depth_slope: rdp_depth::slope(planes[DEPTH].across, planes[DEPTH].down),
        };
        self.work += TRIANGLE;
        self.draw(&shape, &primitive, ram);
    }

    pub(crate) fn texture_rectangle(&mut self, word: u64, more: u64, flip: bool, ram: &mut Ram) {
        let coordinate = |shift: u32| (more >> shift & 0xFFFF) as u16 as i16;
        let (s, t) = (coordinate(48), coordinate(32));
        // Steps have ten bits of fraction, coordinates have five.
        let (across, down) = (coordinate(16), coordinate(0));
        let tile = (word >> 24 & 7) as usize;
        if self.modes.cycle == Cycle::Copy {
            self.copy_rectangle(word, tile, (s, t), (across, down), ram);
            return;
        }
        let mut planes = [Plane::default(); VALUES];
        for (n, start) in [s, t].into_iter().enumerate() {
            planes[S + n].start = i32::from(start) << 16;
        }
        let (s, t) = if flip { (S + 1, S) } else { (S, S + 1) };
        let (across, down) = if flip { (down, across) } else { (across, down) };
        planes[s].across = i32::from(across) << 11;
        planes[t].along = i32::from(down) << 11;
        planes[t].down = planes[t].along;
        self.rectangle(word, planes, tile, true, ram);
    }

    pub(crate) fn fill_rectangle(&mut self, word: u64, ram: &mut Ram) {
        if self.modes.cycle == Cycle::Fill {
            self.fill(word, ram);
        } else {
            self.rectangle(word, [Plane::default(); VALUES], 0, false, ram);
        }
    }

    fn rectangle(
        &mut self,
        word: u64,
        planes: [Plane; VALUES],
        tile: usize,
        has_texture: bool,
        ram: &mut Ram,
    ) {
        let shape = Shape {
            edges: Edges::of_rectangle(word),
            planes,
            steps: steps(&planes),
            late: [0; VALUES],
            has_shade: false,
        };
        let primitive = Primitive {
            tile,
            last_size: 0,
            has_texture,
            has_depth: false,
            depth_slope: 1,
        };
        self.work += RECTANGLE;
        self.draw(&shape, &primitive, ram);
    }

    fn draw(&mut self, shape: &Shape, primitive: &Primitive, ram: &mut Ram) {
        self.drawn.1 += 1;
        let scissor = self.scissor;
        let is_flat = self.modes.is_flat();
        let mut values = shape.planes.map(|plane| plane.start);
        let ramps: [Eight; VALUES] = shape
            .steps
            .map(|step| each(|i| step.wrapping_mul(i as i32)));

        shape.edges.walk(&scissor, |line, is_drawn| {
            if is_drawn {
                if is_flat {
                    let pixels = line.pixels();
                    self.fill_pixels(pixels.start, pixels.end, line.y, ram);
                } else {
                    self.add_line(line, &values, &ramps, shape, primitive, ram);
                }
            }
            for (value, plane) in values.iter_mut().zip(&shape.planes) {
                *value = value.wrapping_add(plane.along);
            }
        });
        self.flush(primitive, ram);
    }

    /// Whether the coordinates of the pixels next to each one are needed.
    fn has_neighbours(&self) -> bool {
        let two_cycles = self.modes.cycle == Cycle::Two;
        let needs = &self.combiner.needs[usize::from(two_cycles)];
        self.modes.lod || needs.lod_fraction || !two_cycles && needs.textures[1]
    }

    /// Puts the pixels of a line into the batch.
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
    fn add_line(
        &mut self,
        line: &Line,
        values: &[i32; VALUES],
        ramps: &[Eight; VALUES],
        shape: &Shape,
        primitive: &Primitive,
        ram: &mut Ram,
    ) {
        let pixels = line.pixels();
        if pixels.is_empty() {
            return;
        }
        let (mut x, end) = (pixels.start, pixels.end);
        // Pixels in between are covered as a whole.
        let full_from = (line
            .from
            .iter()
            .fold(i32::MIN, |a, b| a.max(*b))
            .saturating_add(3))
            >> 2;
        let full_to = line.to.iter().fold(i32::MAX, |a, b| a.min(*b)) >> 2;

        let count = (end - x) as u64;
        self.drawn.0 += count;
        self.work += time_to_draw(&self.modes, &self.image, count);

        // Not all bits of the numbers are wired up. These rules are measured.
        let distance = x - (line.origin >> 16);
        let part = (line.origin & 0xFFFF) >> 8;
        let mut values: [i32; VALUES] = std::array::from_fn(|n| {
            let whole = shape.planes[n].across >> 8 & !1;
            let start = (values[n] & !0x1FF).wrapping_add(shape.late[n]);
            let start = start.wrapping_sub(whole.wrapping_mul(part)) & !0x3FF;
            start.wrapping_add(shape.steps[n].wrapping_mul(distance))
        });
        let has_neighbours = self.has_neighbours();
        let two_cycles = self.modes.cycle == Cycle::Two;
        let row = (self.image.address >> self.image.size.saturating_sub(1)) as i32
            + line.y * self.image.width as i32;

        while x < end {
            if self.batch.count >= BATCH {
                self.flush(primitive, ram);
            }
            let batch = &mut *self.batch;
            let at = batch.count;
            let length = (end - x).min(8).min((BATCH - at) as i32);
            batch.count += length as usize;

            macro_rules! put {
                ($target:expr, $value:expr) => {
                    $target.as_flattened_mut()[at..at + 8].copy_from_slice(&$value)
                };
            }
            put!(batch.x, each(|i| x + i as i32));
            put!(batch.y, [line.y; 8]);
            put!(batch.at, each(|i| row + x + i as i32));

            let is_full = x >= full_from && x + length <= full_to;
            // How far the first covered point is from the corner of the pixel.
            let (mut to_right, mut to_bottom) = ([0; 8], [0; 8]);
            if is_full {
                put!(batch.coverage, [8; 8]);
                put!(batch.centre, [-1; 8]);
            } else {
                let mut coverage = [0; 8];
                let mut centre = [0; 8];
                for quarter in (0..4).rev() {
                    let (from, to) = (line.from[quarter], line.to[quarter]);
                    for place in [2, 0] {
                        let offset = place + (quarter as i32 & 1);
                        let inside = each(|i| {
                            let point = (x + i as i32) * 4 + offset;
                            -i32::from(point >= from) & -i32::from(point < to)
                        });
                        coverage = each(|i| coverage[i] - inside[i]);
                        to_right = each(|i| offset & inside[i] | to_right[i] & !inside[i]);
                        to_bottom =
                            each(|i| quarter as i32 & inside[i] | to_bottom[i] & !inside[i]);
                        centre = inside;
                    }
                }
                put!(batch.coverage, coverage);
                put!(batch.centre, centre);
            }

            // Edges get the value at a point inside of the triangle.
            let value = |n: usize| -> Eight {
                let plane = &shape.planes[n];
                let plain = each(|i| values[n].wrapping_add(ramps[n][i]));
                if is_full {
                    return plain;
                }
                // In quarters of a pixel, with two bits more than the result has.
                let cut = if n == DEPTH { 10 } else { 14 };
                let (across, down) = (plane.across >> cut, plane.down >> cut);
                each(|i| {
                    let fine = (plain[i] >> cut << 2)
                        .wrapping_add(across.wrapping_mul(to_right[i]))
                        .wrapping_add(down.wrapping_mul(to_bottom[i]));
                    fine << (cut - 2)
                })
            };
            if shape.has_shade {
                for n in 0..4 {
                    let value = value(n);
                    put!(batch.shade[n], each(|i| (value[i] >> 16).clamp(0, 255)));
                }
            } else {
                for n in 0..4 {
                    put!(batch.shade[n], [0; 8]);
                }
            }
            if primitive.has_texture {
                let plain = |n: usize| each(|i| values[S + n].wrapping_add(ramps[S + n][i]) >> 16);
                put!(batch.s, plain(0));
                put!(batch.t, plain(1));
                put!(batch.w, plain(2));
                if has_neighbours {
                    for n in 0..3 {
                        let plane = &shape.planes[S + n];
                        let right = shape.steps[S + n];
                        let other = if two_cycles {
                            plane.down
                        } else {
                            right.wrapping_mul(2)
                        };
                        for (step, next) in
                            [right, other].into_iter().zip(&mut batch.lod.neighbours)
                        {
                            let value = values[S + n].wrapping_add(step);
                            put!(next[n], each(|i| value.wrapping_add(ramps[S + n][i]) >> 16));
                        }
                    }
                }
            }
            if primitive.has_depth {
                let value = value(DEPTH);
                // 15 bits and three of the fraction. Below nothing and above all are cut off.
                put!(batch.depth, each(|i| (value[i] >> 13).clamp(0, 0x3FFFF)));
            }
            for (value, step) in values.iter_mut().zip(&shape.steps) {
                *value = value.wrapping_add(step.wrapping_mul(length));
            }
            x += length;
        }
    }

    fn fill(&mut self, word: u64, ram: &mut Ram) {
        let scissor = self.scissor;
        let (pixels, lines) = whole_pixels(word, &scissor);
        for y in lines {
            if scissor.shows(y) {
                self.fill_pixels(pixels.start, pixels.end, y, ram);
            }
        }
    }

    fn fill_pixels(&mut self, from: i32, to: i32, y: i32, ram: &mut Ram) {
        if from >= to {
            return;
        }
        let image = self.image;
        let bytes = image.size.saturating_sub(1);
        self.work += time_to_fill(&image, (to - from) as u64);
        let row = (image.address >> bytes) as i32 + y * image.width as i32;
        let (from, to) = ((row + from) as u32, (row + to) as u32);
        let colour = self.fill_colour;
        match image.size {
            2 => {
                let mut at = from;
                while at < to {
                    if at & 1 == 0 && at + 1 < to {
                        ram.write32(at * 2, colour);
                        ram.set_hidden(at * 2, colour);
                        at += 2;
                        continue;
                    }
                    let half = if at & 1 == 0 { colour >> 16 } else { colour } as u16;
                    ram.write16(at * 2, half);
                    let hidden = if half & 1 != 0 { 3 } else { 0 };
                    ram.hidden[at as usize & (crate::memory::RAM / 2 - 1)] = hidden;
                    at += 1;
                }
            }
            3 => (from..to).for_each(|at| ram.write32(at * 4, colour)),
            _ => (from..to).for_each(|at| {
                ram.write8(at, (colour >> (8 * (3 - at % 4))) as u8);
            }),
        }
    }

    /// Copies texels as they are.
    fn copy_rectangle(
        &mut self,
        word: u64,
        tile: usize,
        (s, t): (i16, i16),
        (across, down): (i16, i16),
        ram: &mut Ram,
    ) {
        let field = |shift: u32| (word >> shift & 0xFFF) as i32 >> 2;
        let top = field(0);
        let (pixels, lines) = whole_pixels(word, &self.scissor);
        let descriptor = self.textures.tiles[tile];
        let row = (self.image.address >> self.image.size.saturating_sub(1)) as i32;
        // A step is meant for the 64 bits that are copied at once.
        let across = i32::from(across) >> if self.image.size == 1 { 3 } else { 2 };
        for y in lines {
            self.work += time_to_copy((pixels.end - pixels.start).max(0) as u64);
            if !self.scissor.shows(y) {
                continue;
            }
            let t = i32::from(t) + ((i32::from(down) * (y - top)) >> 5);
            let t = wrap_one(t, &descriptor.t);
            for x in pixels.clone() {
                // It begins with the first texel also if the left side is cut off.
                let s = i32::from(s) + ((across * (x - pixels.start)) >> 5);
                let s = wrap_one(s, &descriptor.s);
                let raw = self.textures.raw(&descriptor, s, t);
                let at = (row + y * self.image.width as i32 + x) as u32;
                if self.image.size == 1 {
                    if !self.modes.compare_alpha || i32::from(raw & 0xFF) >= self.constants.blend[3]
                    {
                        ram.write8(at, raw as u8);
                    }
                } else if !self.modes.compare_alpha || raw & 1 != 0 {
                    ram.write16(at * 2, raw);
                    let hidden = if raw & 1 != 0 { 3 } else { 0 };
                    ram.hidden[at as usize & (crate::memory::RAM / 2 - 1)] = hidden;
                }
            }
        }
    }
}

/// The texel for a coordinate in copy mode, which never clamps.
fn wrap_one(value: i32, axis: &crate::rdp_texture::Axis) -> usize {
    let shifted = if axis.shift <= 10 {
        value >> axis.shift
    } else {
        i32::from((value << (16 - axis.shift)) as i16)
    };
    let texel = (shifted - (axis.low << 3)) >> 5;
    if axis.mask == 0 {
        return texel as usize & 0x3FF;
    }
    let turned = if axis.mirror && texel >> axis.mask & 1 != 0 {
        !texel
    } else {
        texel
    };
    turned as usize & ((1 << axis.mask) - 1)
}
