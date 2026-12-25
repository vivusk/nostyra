//! From triangles and rectangles to pixels.

use crate::memory::Ram;
use crate::rdp::Rdp;
use crate::rdp_depth;
use crate::rdp_modes::Cycle;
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

/// The three edges. All x have 16 bits of fraction, all y are in quarters of a line.
struct Shape {
    top: i32,
    middle: i32,
    bottom: i32,
    /// The long edge is the left one.
    long_is_left: bool,
    long: (i32, i32),
    upper: (i32, i32),
    lower: (i32, i32),
    planes: [Plane; VALUES],
    has_shade: bool,
}

/// One line of a shape: where each quarter of it begins and ends, in quarters of a pixel.
struct Line {
    y: i32,
    from: [i32; 4],
    to: [i32; 4],
}

fn sign_extend(value: u64, bits: u32) -> i32 {
    ((value as u32) << (32 - bits)) as i32 >> (32 - bits)
}

/// Eight numbers of 32 bits whose upper halves are in one word and the lower ones in another.
fn join(high: u64, low: u64) -> [i32; 4] {
    std::array::from_fn(|n| {
        let shift = 48 - 16 * n;
        ((high >> shift & 0xFFFF) << 16 | low >> shift & 0xFFFF) as i32
    })
}

impl Rdp {
    pub(crate) fn triangle(&mut self, code: u32, words: &[u64], ram: &mut Ram) {
        let y = |shift: u32| sign_extend(words[0] >> shift, 14);
        let edge = |word: u64| (sign_extend(word >> 32, 28), sign_extend(word, 30));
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
        let shape = Shape {
            top: y(0),
            middle: y(16),
            bottom: y(32),
            long_is_left: words[0] >> 55 & 1 != 0,
            lower: edge(words[1]),
            long: edge(words[2]),
            upper: edge(words[3]),
            planes,
            has_shade,
        };
        let primitive = Primitive {
            tile: (words[0] >> 48 & 7) as usize,
            has_texture,
            has_depth,
            depth_slope: rdp_depth::slope(planes[DEPTH].across, planes[DEPTH].down),
        };
        self.work += 16 + words.len() as u64;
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
        let field = |shift: u32| (word >> shift & 0xFFF) as i32;
        let (left, right) = ((field(12) << 14, 0), (field(44) << 14, 0));
        let shape = Shape {
            top: field(0),
            middle: field(32),
            bottom: field(32),
            long_is_left: true,
            long: left,
            upper: right,
            lower: right,
            planes,
            has_shade: false,
        };
        let primitive = Primitive {
            tile,
            has_texture,
            has_depth: false,
            depth_slope: self.depth_slope,
        };
        self.work += 16;
        self.draw(&shape, &primitive, ram);
    }

    /// Goes down the edges line by line.
    fn draw(&mut self, shape: &Shape, primitive: &Primitive, ram: &mut Ram) {
        self.drawn.1 += 1;
        let scissor = self.scissor;
        let bottom = shape.bottom.min(scissor.bottom);
        let top = shape.top.max(scissor.top);
        let is_flat = matches!(self.modes.cycle, Cycle::Fill | Cycle::Copy);
        let mut long = shape.long.0;
        let mut short = shape.upper.0;
        let mut values = shape.planes.map(|plane| plane.start);
        let ramps: [Eight; VALUES] = shape
            .planes
            .map(|plane| each(|i| plane.across.wrapping_mul(i as i32)));

        for y in shape.top >> 2..=(bottom - 1) >> 2 {
            let origin = long;
            let mut line = Line {
                y,
                from: [i32::MAX; 4],
                to: [i32::MIN; 4],
            };
            for quarter in 0..4 {
                let at = y * 4 + quarter as i32;
                if at == shape.middle {
                    short = shape.lower.0;
                }
                if at >= top && at < bottom {
                    let (left, right) = if shape.long_is_left {
                        (long, short)
                    } else {
                        (short, long)
                    };
                    // The first quarter of a pixel at or behind the edge.
                    let round = |x: i32| x.saturating_add(0x3FFF) >> 14;
                    let from = round(left).max(scissor.left);
                    let to = round(right).min(scissor.right);
                    if from < to {
                        (line.from[quarter], line.to[quarter]) = (from, to);
                    }
                }
                long = long.wrapping_add(shape.long.1 >> 2);
                let step = if at >= shape.middle {
                    shape.lower.1
                } else {
                    shape.upper.1
                };
                short = short.wrapping_add(step >> 2);
            }
            let skipped = scissor.interlaced && (y & 1 != 0) != scissor.odd;
            if y * 4 + 3 >= top && !skipped {
                if is_flat {
                    self.fill_line(&line, ram);
                } else {
                    self.add_line(&line, origin, &values, &ramps, shape, primitive, ram);
                }
            }
            for (value, plane) in values.iter_mut().zip(&shape.planes) {
                *value = value.wrapping_add(plane.along);
            }
        }
        self.flush(primitive, ram);
    }

    /// Puts the pixels of a line into the batch.
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
    fn add_line(
        &mut self,
        line: &Line,
        origin: i32,
        values: &[i32; VALUES],
        ramps: &[Eight; VALUES],
        shape: &Shape,
        primitive: &Primitive,
        ram: &mut Ram,
    ) {
        let first = line.from.iter().fold(i32::MAX, |a, b| a.min(*b));
        let last = line.to.iter().fold(i32::MIN, |a, b| a.max(*b));
        if first >= last {
            return;
        }
        let (mut x, end) = (first >> 2, (last + 3) >> 2);
        // Pixels in between are covered as a whole.
        let full_from = (line
            .from
            .iter()
            .fold(i32::MIN, |a, b| a.max(*b))
            .saturating_add(3))
            >> 2;
        let full_to = line.to.iter().fold(i32::MAX, |a, b| a.min(*b)) >> 2;

        let count = (end - x) as u64;
        self.count_pixels(count);

        let distance = x - (origin >> 16);
        let part = (origin & 0xFFFF) >> 8;
        let mut values: [i32; VALUES] = std::array::from_fn(|n| {
            let across = shape.planes[n].across;
            values[n]
                .wrapping_add(across.wrapping_mul(distance))
                .wrapping_sub((across >> 8).wrapping_mul(part))
        });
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
                let (across, down) = (plane.across >> 2, plane.down >> 2);
                each(|i| {
                    plain[i]
                        .wrapping_add(across.wrapping_mul(to_right[i]))
                        .wrapping_add(down.wrapping_mul(to_bottom[i]))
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
            }
            if primitive.has_depth {
                let value = value(DEPTH);
                // 15 bits and three of the fraction. Below nothing and above all are cut off.
                put!(batch.depth, each(|i| (value[i] >> 13).clamp(0, 0x3FFFF)));
            }
            for (value, plane) in values.iter_mut().zip(&shape.planes) {
                *value = value.wrapping_add(plane.across.wrapping_mul(length));
            }
            x += length;
        }
    }

    /// The time for some pixels: the pipeline, or memory if that is slower.
    fn count_pixels(&mut self, count: u64) {
        let modes = &self.modes;
        let cycles = if modes.cycle == Cycle::Two { 2 } else { 1 };
        let colour = 1 + u64::from(modes.read_image);
        let depth = u64::from(modes.compare_depth) + u64::from(modes.write_depth);
        let bytes = (colour << self.image.size.saturating_sub(1)) + depth * 2;
        // About six bytes per cycle.
        self.drawn.0 += count;
        self.work += 4 + (count * cycles).max(count * bytes / 6);
    }

    fn fill_line(&mut self, line: &Line, ram: &mut Ram) {
        let first = line.from.iter().fold(i32::MAX, |a, b| a.min(*b));
        let last = line.to.iter().fold(i32::MIN, |a, b| a.max(*b));
        if first < last {
            self.fill_pixels(first >> 2, (last + 3) >> 2, line.y, ram);
        }
    }

    fn fill(&mut self, word: u64, ram: &mut Ram) {
        let field = |shift: u32| (word >> shift & 0xFFF) as i32 >> 2;
        let scissor = self.scissor;
        let from = field(12).max(scissor.left >> 2);
        // Here the border on the right belongs to the rectangle.
        let to = (field(44) + 1).min((scissor.right + 3) >> 2);
        let lines = field(0).max(scissor.top >> 2)..(field(32) + 1).min((scissor.bottom + 3) >> 2);
        for y in lines {
            if !scissor.interlaced || (y & 1 != 0) == scissor.odd {
                self.fill_pixels(from, to, y, ram);
            }
        }
    }

    fn fill_pixels(&mut self, from: i32, to: i32, y: i32, ram: &mut Ram) {
        if from >= to {
            return;
        }
        let image = self.image;
        let bytes = image.size.saturating_sub(1);
        self.work += 4 + ((to - from) as u64) / (8 >> bytes);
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
        let scissor = self.scissor;
        let (left, top) = (field(12), field(0));
        let from = left.max(scissor.left >> 2);
        let to = (field(44) + 1).min((scissor.right + 3) >> 2);
        let descriptor = self.textures.tiles[tile];
        let row = (self.image.address >> self.image.size.saturating_sub(1)) as i32;
        // A step is meant for the 64 bits that are copied at once.
        let across = i32::from(across) >> if self.image.size == 1 { 3 } else { 2 };
        for y in top.max(scissor.top >> 2)..(field(32) + 1).min((scissor.bottom + 3) >> 2) {
            self.work += 4 + (to - from).max(0) as u64 / 4;
            let t = i32::from(t) + (i32::from(down) * (y - top) >> 5);
            let t = wrap_one(t, &descriptor.t);
            for x in from..to {
                let s = i32::from(s) + (across * (x - left) >> 5);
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
