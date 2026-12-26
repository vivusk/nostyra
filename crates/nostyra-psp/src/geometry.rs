//! From vertices in memory to faces on the screen, sorted into bands of rows. Every chunk of
//! drawings is worked on by one thread, and needs nothing but what it holds.

use std::sync::Arc;

use crate::face::{Corner, Face, Needs};
use crate::ge_state::{cmd, Affine, State};
use crate::light::{unit, Lights};
use crate::maths;
use crate::style::Style;
use crate::vertex::{Layout, Vertex};

/// Rows of a band.
pub const BAND: usize = 16;
/// Bands of the highest picture.
pub const BANDS: usize = 1024 / BAND;

/// The registers of drawings that have them in common.
pub struct Setup {
    pub state: State,
    pub style: Style,
    pub layout: Layout,
}

/// Kinds of primitives.
pub mod primitive {
    pub const POINTS: u8 = 0;
    pub const LINES: u8 = 1;
    pub const LINE_STRIP: u8 = 2;
    pub const TRIANGLES: u8 = 3;
    pub const STRIP: u8 = 4;
    pub const FAN: u8 = 5;
}

pub struct Draw {
    pub setup: Arc<Setup>,
    pub primitive: u8,
    /// Vertices that it names.
    pub count: usize,
    /// Where its vertices are in the chunk's data, and how many.
    pub vertices: usize,
    pub vertex_count: usize,
    /// Where its indices are in the chunk's, if it has some.
    pub indices: Option<usize>,
}

/// Some drawings with everything they need.
#[derive(Default)]
pub struct Chunk {
    pub draws: Vec<Draw>,
    pub data: Vec<u8>,
    pub indices: Vec<u16>,
    pub vertices: usize,
}

/// What becomes of them.
#[derive(Default)]
pub struct Baked {
    pub draws: Vec<Arc<Setup>>,
    pub faces: Vec<Face>,
    /// Numbers of faces, by band.
    pub bins: Vec<Vec<u32>>,
}

/// A vertex on its way.
#[derive(Clone, Copy, Default)]
struct Warped {
    /// Before the division.
    clip: [f32; 4],
    /// What the place in the texture was divided by.
    factor: f32,
    corner: Corner,
    /// In front of the eye, and not too far to the side.
    is_seen: bool,
    is_behind: bool,
}

#[inline(always)]
fn place(m: &Affine, [x, y, z]: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| m[i] * x + m[3 + i] * y + m[6 + i] * z + m[9 + i])
}

#[inline(always)]
fn turn(m: &Affine, [x, y, z]: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| m[i] * x + m[3 + i] * y + m[6 + i] * z)
}

/// First `b`, then `a`.
pub fn join(a: &Affine, b: &Affine) -> Affine {
    let mut both = [0.0; 12];
    for column in 0..4 {
        let from = [b[column * 3], b[column * 3 + 1], b[column * 3 + 2]];
        let to = if column == 3 {
            place(a, from)
        } else {
            turn(a, from)
        };
        both[column * 3..column * 3 + 3].copy_from_slice(&to);
    }
    both
}

#[inline(always)]
pub fn project(m: &[f32; 16], [x, y, z]: [f32; 3]) -> [f32; 4] {
    std::array::from_fn(|i| m[i] * x + m[4 + i] * y + m[8 + i] * z + m[12 + i])
}

/// Everything that is the same for all vertices of a drawing.
struct Warp<'a> {
    state: &'a State,
    layout: &'a Layout,
    factors: [f32; 8],
    view: Affine,
    /// From the world to before the division.
    whole: [f32; 16],
    scale: [f32; 3],
    center: [f32; 3],
    offset: [i32; 2],
    has_fog: bool,
    fog: [f32; 2],
    lights: Option<Lights>,
    color: u32,
    texture_mode: u32,
    texture_source: u32,
    texture_scale: [f32; 2],
    texture_offset: [f32; 2],
    size: [f32; 2],
}

impl<'a> Warp<'a> {
    fn new(setup: &'a Setup) -> Self {
        let state = &setup.state;
        let view = join(&state.view, &state.world);
        let p = &state.projection;
        let mut whole = [0.0; 16];
        for column in 0..4 {
            let v = &view[column * 3..column * 3 + 3];
            for row in 0..4 {
                let last = if column == 3 { p[12 + row] } else { 0.0 };
                whole[column * 4 + row] =
                    p[row] * v[0] + p[4 + row] * v[1] + p[8 + row] * v[2] + last;
            }
        }
        let size = setup.style.look.as_ref().map_or([1.0; 2], |look| {
            let level = &look.texture.key.levels[0];
            [level.wide_bits, level.high_bits].map(|bits| (1_u32 << bits) as f32)
        });
        let places = state.get(cmd::TEXTURE_PLACES);
        Self {
            state,
            layout: &setup.layout,
            factors: std::array::from_fn(|i| state.float(cmd::MORPH_WEIGHT + i)),
            view,
            whole,
            scale: state.floats(cmd::VIEWPORT),
            center: state.floats(cmd::VIEWPORT + 3),
            offset: [
                (state.get(cmd::OFFSET_X) & 0xFFFF) as i32,
                (state.get(cmd::OFFSET_Y) & 0xFFFF) as i32,
            ],
            has_fog: setup.style.fog.is_some(),
            fog: [state.float(cmd::FOG_END), state.float(cmd::FOG_RANGE)],
            lights: state.is_on(cmd::HAS_LIGHT).then(|| Lights::new(state)),
            color: state.get(cmd::AMBIENT) | (state.get(cmd::AMBIENT_ALPHA) & 0xFF) << 24,
            texture_mode: places & 3,
            texture_source: places >> 8 & 3,
            texture_scale: [
                state.float(cmd::TEXTURE_SCALE),
                state.float(cmd::TEXTURE_SCALE + 1),
            ],
            texture_offset: [
                state.float(cmd::TEXTURE_SCALE + 2),
                state.float(cmd::TEXTURE_SCALE + 3),
            ],
            size,
        }
    }

    /// Already on the screen.
    fn flat(&self, vertex: &Vertex) -> Warped {
        let [x, y, z] = vertex.position;
        Warped {
            corner: Corner {
                x: (x * 16.0) as i32,
                y: (y * 16.0) as i32,
                depth: z.clamp(0.0, 65535.0),
                texture: vertex.texture,
                near: 1.0,
                color: vertex.color.unwrap_or(self.color),
                shine: 0,
                fog: 255.0,
            },
            clip: [0.0; 4],
            factor: 1.0,
            is_seen: (-4096.0..4096.0).contains(&x) && (-4096.0..4096.0).contains(&y),
            is_behind: false,
        }
    }

    fn skin(&self, vertex: &mut Vertex) {
        let mut position = [0.0; 3];
        let mut normal = [0.0; 3];
        let weights = &vertex.weights[..self.layout.weights];
        for (bone, &weight) in self.state.bones.iter().zip(weights) {
            if weight == 0.0 {
                continue;
            }
            let there = place(bone, vertex.position);
            let way = turn(bone, vertex.normal);
            for i in 0..3 {
                position[i] += there[i] * weight;
                normal[i] += way[i] * weight;
            }
        }
        vertex.position = position;
        vertex.normal = normal;
    }

    #[inline(always)]
    fn solid(&self, mut vertex: Vertex) -> Warped {
        if self.layout.weights > 0 {
            self.skin(&mut vertex);
        }
        let clip = project(&self.whole, vertex.position);
        let mut color = vertex.color.unwrap_or(self.color);
        let mut shine = 0;
        let (mut position, mut normal) = ([0.0; 3], [0.0; 3]);
        if self.lights.is_some() || self.texture_mode != 0 {
            if self.state.is_on(cmd::TURNS_NORMALS) {
                vertex.normal = vertex.normal.map(|value| -value);
            }
            position = place(&self.state.world, vertex.position);
            normal = unit(turn(&self.state.world, vertex.normal));
        }
        if let Some(lights) = &self.lights {
            (color, shine) = lights.shine(position, normal, vertex.color);
        }
        let mut fog = 255.0;
        if self.has_fog {
            let [x, y, z] = vertex.position;
            let m = &self.view;
            let depth = m[2] * x + m[5] * y + m[8] * z + m[11];
            fog = ((depth + self.fog[0]) * self.fog[1]).clamp(0.0, 1.0) * 255.0;
        }
        let mut near_factor = 1.0;
        let texture = match self.texture_mode {
            1 => {
                let source = match self.texture_source {
                    0 => vertex.position,
                    1 => [vertex.texture[0], vertex.texture[1], 1.0],
                    2 => unit(vertex.normal),
                    _ => vertex.normal,
                };
                let [s, t, q] = place(&self.state.texture, source);
                if q != 0.0 {
                    near_factor = q;
                    [s / q, t / q]
                } else {
                    [s, t]
                }
            }
            2 => Lights::places(self.state, position, normal),
            _ => [0, 1].map(|i| vertex.texture[i] * self.texture_scale[i] + self.texture_offset[i]),
        };
        let corner = Corner {
            texture: [texture[0] * self.size[0], texture[1] * self.size[1]],
            near: near_factor,
            color,
            shine,
            fog,
            ..Corner::default()
        };
        self.to_screen(clip, corner)
    }

    /// The division. The corner has everything but its place, and `near` is the factor of its
    /// texture.
    #[inline(always)]
    fn to_screen(&self, clip: [f32; 4], mut corner: Corner) -> Warped {
        let [x, y, z, w] = clip;
        let is_behind = z < -w;
        let factor = corner.near;
        let mut is_seen = false;
        if w > 0.0 {
            let near = 1.0 / w;
            let across = x * near * self.scale[0] + self.center[0];
            let along = y * near * self.scale[1] + self.center[1];
            let depth = z * near * self.scale[2] + self.center[2];
            // Drawings that go farther than this disappear as a whole.
            is_seen = (0.0..4096.0).contains(&across) && (0.0..4096.0).contains(&along);
            if is_seen {
                corner.x = (across * 16.0) as i32 - self.offset[0];
                corner.y = (along * 16.0) as i32 - self.offset[1];
            }
            corner.depth = depth.clamp(0.0, 65535.0);
            corner.near *= near;
        }
        Warped {
            clip,
            factor,
            corner,
            is_seen,
            is_behind,
        }
    }

    /// The point between two vertices that is just in front of the eye.
    fn cut(&self, a: &Warped, b: &Warped) -> Warped {
        let (from, to) = (a.clip[2] + a.clip[3], b.clip[2] + b.clip[3]);
        let part = from / (from - to);
        let mix = |a: f32, b: f32| a + (b - a) * part;
        let mix_color = |a: u32, b: u32| {
            let (a, b) = (a.to_le_bytes(), b.to_le_bytes());
            u32::from_le_bytes(std::array::from_fn(|i| {
                (mix(f32::from(a[i]), f32::from(b[i])) + 0.5) as u8
            }))
        };
        let mut clip: [f32; 4] = std::array::from_fn(|i| mix(a.clip[i], b.clip[i]));
        // Exactly there, whatever the digits say.
        clip[2] = -clip[3];
        let factors = [a.factor, b.factor];
        let mut factor = mix(a.factor, b.factor);
        let (a, b) = (&a.corner, &b.corner);
        let mut texture = [0, 1].map(|i| mix(a.texture[i] * factors[0], b.texture[i] * factors[1]));
        if factor == 0.0 {
            factor = 1.0;
        } else if factor != 1.0 {
            texture = texture.map(|place| place / factor);
        }
        let corner = Corner {
            texture,
            near: factor,
            color: mix_color(a.color, b.color),
            shine: mix_color(a.shine, b.shine),
            fog: mix(a.fog, b.fog),
            ..Corner::default()
        };
        self.to_screen(clip, corner)
    }
}

/// Puts the faces of one drawing into a [`Baked`].
struct Builder<'a> {
    baked: &'a mut Baked,
    setup: &'a Setup,
    warp: Warp<'a>,
    needs: Needs,
    /// The sign of the area of faces that are not drawn: rows go down, so areas are above 0
    /// for corners that go round clockwise.
    hidden: Option<bool>,
    levels: usize,
}

impl Builder<'_> {
    fn add(&mut self, face: Face) {
        let rows = face.rows;
        let number = self.baked.faces.len() as u32;
        self.baked.faces.push(face);
        let last = (rows[1] - 1) as usize / BAND;
        for band in &mut self.baked.bins[rows[0] as usize / BAND..=last.min(BANDS - 1)] {
            band.push(number);
        }
    }

    fn finish(&mut self, mut face: Face, density: f32) {
        if let Some(look) = &self.setup.style.look {
            let mut level = 0.0;
            if self.levels > 1 {
                level = look.level_bias;
                if look.level_mode == 0 && density > 0.0 {
                    level += maths::log2(density) * 0.5;
                }
            }
            face.is_soft = look.is_soft[usize::from(if self.levels > 1 {
                level <= 0.0
            } else {
                density <= 1.0
            })];
            // Rounds to the nearest one. No number is 0.
            let level = ((level + 0.5) as i32).clamp(0, self.levels as i32 - 1);
            face.level = level as u8;
        }
        self.add(face);
    }

    fn screen_triangle(&mut self, corners: &[Corner; 3]) {
        let area = Face::area(corners);
        if self.hidden.is_some_and(|hidden| (area > 0) == hidden) {
            return;
        }
        if let Some(face) = Face::triangle(corners, area, &self.needs) {
            let density = if self.needs.texture {
                face.density(corners, area)
            } else {
                1.0
            };
            self.finish(face, density);
        }
    }

    fn triangle(&mut self, corners: [&Warped; 3]) {
        if corners.iter().any(|corner| corner.is_behind) {
            self.cut_triangle(corners);
        } else if corners.iter().all(|corner| corner.is_seen) {
            self.screen_triangle(&corners.map(|corner| corner.corner));
        }
    }

    /// A triangle that is partly behind the eye.
    #[inline(never)]
    fn cut_triangle(&mut self, corners: [&Warped; 3]) {
        if corners.iter().all(|corner| corner.is_behind)
            || !self.setup.state.is_on(cmd::CLAMPS_DEPTH)
        {
            return;
        }
        let mut rest = Vec::with_capacity(4);
        for i in 0..3 {
            let (a, b) = (corners[i], corners[(i + 1) % 3]);
            if !a.is_behind {
                rest.push(*a);
            }
            if a.is_behind != b.is_behind {
                // From the same side for both triangles that share it.
                let cut = if a.is_behind {
                    self.warp.cut(b, a)
                } else {
                    self.warp.cut(a, b)
                };
                rest.push(cut);
            }
        }
        if !rest.iter().all(|corner| corner.is_seen) {
            return;
        }
        let color = corners[2].corner.color;
        for i in 1..rest.len() - 1 {
            let mut triangle = [rest[0].corner, rest[i].corner, rest[i + 1].corner];
            if !self.needs.is_smooth {
                triangle[2].color = color;
            }
            self.screen_triangle(&triangle);
        }
    }

    fn sprite(&mut self, a: &Warped, b: &Warped) {
        if a.is_behind || b.is_behind || !a.is_seen || !b.is_seen {
            return;
        }
        let (a, b) = (&a.corner, &b.corner);
        if let Some(face) = Face::sprite(a, b, &self.needs) {
            let texels = (b.texture[0] - a.texture[0]) * (b.texture[1] - a.texture[1]);
            let dots = (b.x - a.x) as f32 * (b.y - a.y) as f32 / 256.0;
            self.finish(face, (texels / dots).abs());
        }
    }

    /// A line is as wide as one dot.
    fn line(&mut self, a: &Warped, b: &Warped) {
        if a.is_behind || b.is_behind || !a.is_seen || !b.is_seen {
            return;
        }
        let is_steep = (b.corner.y - a.corner.y).abs() > (b.corner.x - a.corner.x).abs();
        let moved = |corner: &Corner, by: i32| {
            let mut corner = *corner;
            if is_steep {
                corner.x += by;
            } else {
                corner.y += by;
            }
            corner
        };
        let hidden = self.hidden.take();
        let (a, b) = (&a.corner, &b.corner);
        self.screen_triangle(&[moved(a, 0), moved(a, 16), moved(b, 0)]);
        self.screen_triangle(&[moved(a, 16), moved(b, 16), moved(b, 0)]);
        self.hidden = hidden;
    }

    fn point(&mut self, a: &Warped) {
        if a.is_behind || !a.is_seen {
            return;
        }
        let mut end = a.corner;
        end.x += 16;
        end.y += 16;
        if let Some(face) = Face::sprite(&a.corner, &end, &self.needs) {
            self.finish(face, 1.0);
        }
    }
}

/// Does the first half of the work for a chunk.
pub fn bake(chunk: &Chunk) -> Baked {
    let mut baked = Baked {
        bins: vec![Vec::new(); BANDS],
        ..Baked::default()
    };
    let mut warped = Vec::new();
    for (number, draw) in chunk.draws.iter().enumerate() {
        let setup = &*draw.setup;
        baked.draws.push(Arc::clone(&draw.setup));
        let warp = Warp::new(setup);
        warped.clear();
        let layout = &setup.layout;
        let vertices = chunk.data[draw.vertices..].chunks_exact(layout.stride.max(1));
        let vertices = vertices.take(draw.vertex_count);
        if layout.is_flat {
            warped.extend(vertices.map(|bytes| warp.flat(&layout.read(bytes, &warp.factors))));
        } else {
            warped.extend(vertices.map(|bytes| warp.solid(layout.read(bytes, &warp.factors))));
        }
        let style = &setup.style;
        let needs = Needs {
            style: number as u32,
            clip: style.clip,
            texture: style.look.is_some(),
            is_smooth: style.is_smooth,
            fog: style.fog.is_some(),
            shine: style.has_shine,
        };
        let state = &setup.state;
        let hides = state.is_on(cmd::HIDES_BACKS) && !style.clears && !layout.is_flat;
        let levels = style.look.as_ref().map_or(1, |look| look.texture.key.count);
        let mut builder = Builder {
            baked: &mut baked,
            setup,
            warp,
            needs,
            hidden: hides.then(|| !state.is_on(cmd::FACE)),
            levels,
        };
        let indices = draw.indices.map(|at| &chunk.indices[at..at + draw.count]);
        let nothing = Warped::default();
        let at = |i: usize| {
            let i = indices.map_or(i, |indices| indices[i].into());
            warped.get(i).unwrap_or(&nothing)
        };
        let count = draw.count;
        match draw.primitive {
            primitive::POINTS => (0..count).for_each(|i| builder.point(at(i))),
            primitive::LINES => (0..count / 2).for_each(|i| builder.line(at(2 * i), at(2 * i + 1))),
            primitive::LINE_STRIP => (1..count).for_each(|i| builder.line(at(i - 1), at(i))),
            primitive::TRIANGLES => {
                for i in 0..count / 3 {
                    builder.triangle([0, 1, 2].map(|j| at(3 * i + j)));
                }
            }
            primitive::STRIP => {
                for i in 2..count {
                    // The last corner stays the last one: it has the colour.
                    let (a, b) = if i % 2 == 0 {
                        (i - 2, i - 1)
                    } else {
                        (i - 1, i - 2)
                    };
                    builder.triangle([at(a), at(b), at(i)]);
                }
            }
            primitive::FAN => {
                for i in 2..count {
                    builder.triangle([at(0), at(i - 1), at(i)]);
                }
            }
            _ => (0..count / 2).for_each(|i| builder.sprite(at(2 * i), at(2 * i + 1))),
        }
    }
    baked
}
