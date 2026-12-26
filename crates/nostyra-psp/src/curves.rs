//! Curved surfaces: Bézier patches, and splines of the third degree. A program gives a grid of
//! points, and gets a finer grid of flat pieces that are drawn like all others. How it is cut,
//! which way it faces and what becomes of its textures was tried out with PPSSPP.

use std::ops::RangeInclusive;

use crate::ge_state::{cmd, State};
use crate::vertex::Vertex;

/// Points of the finer grid that nobody goes beyond. A program that wants more gets larger
/// pieces.
const MOST: usize = 1 << 16;

/// Position, colour and place in the texture of a point.
type Point = [f32; 9];

/// Bits of the type of vertices.
const HAS_COLOR: u32 = 7 << 2;
const IS_FLAT: u32 = 1 << 23;
/// What the finer grid has: texture, normals and positions, all as numbers with a point.
const FINE: u32 = 3 | 3 << 5 | 3 << 7;

/// What is needed of the four points around a place, in one direction.
#[derive(Clone, Copy)]
struct Share {
    first: usize,
    weights: [f32; 4],
    /// The same for the way that the surface goes there.
    slopes: [f32; 4],
    /// How many patches are before it, and how far it is into this one.
    along: f32,
}

/// The points of one direction.
#[derive(Clone, Copy, Debug)]
struct Side {
    points: usize,
    /// Pieces of a patch.
    pieces: usize,
    /// For splines: whether the surface reaches the first point, and the last one.
    ends: Option<[bool; 2]>,
}

impl Side {
    fn patches(&self) -> usize {
        if self.ends.is_some() {
            self.points.saturating_sub(3)
        } else {
            self.points.saturating_sub(1) / 3
        }
    }

    /// Points of the finer grid.
    fn fine(&self) -> usize {
        self.patches() * self.pieces + 1
    }

    fn share(&self, number: usize) -> Share {
        let patch = (number / self.pieces).min(self.patches() - 1);
        let part = (number - patch * self.pieces) as f32 / self.pieces as f32;
        let (first, [weights, slopes]) = match self.ends {
            Some(ends) => (patch, self.spline(patch, part, ends)),
            None => (3 * patch, bezier(part)),
        };
        Share {
            first,
            weights,
            slopes,
            along: patch as f32 + part,
        }
    }

    /// The weights by the formula of Cox and de Boor. Knots are one apart, but where the
    /// surface reaches the end, four of them are at the same place.
    fn spline(&self, patch: usize, part: f32, ends: [bool; 2]) -> [[f32; 4]; 2] {
        let last = self.patches() as i32;
        let knot = |i: i32| {
            let mut place = patch as i32 + i;
            if ends[0] {
                place = place.max(0);
            }
            if ends[1] {
                place = place.min(last);
            }
            place as f32
        };
        let at = patch as f32 + part;
        let mut weights = [1.0, 0.0, 0.0, 0.0];
        let mut slopes = [0.0; 4];
        for degree in 1..=3 {
            let before = weights;
            let mut saved = 0.0;
            let mut saved_slope = 0.0;
            for i in 0..degree {
                let (right, left) = (knot(i as i32 + 1), knot(i as i32 + 1 - degree as i32));
                // The piece that everything is about is in between, so this is not 0.
                let share = before[i] / (right - left);
                weights[i] = saved + (right - at) * share;
                saved = (at - left) * share;
                slopes[i] = saved_slope - degree as f32 * share;
                saved_slope = degree as f32 * share;
            }
            weights[degree] = saved;
            slopes[degree] = saved_slope;
        }
        [weights, slopes]
    }
}

fn bezier(t: f32) -> [[f32; 4]; 2] {
    let s = 1.0 - t;
    [
        [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t],
        [
            -3.0 * s * s,
            3.0 * s * s - 6.0 * s * t,
            6.0 * s * t - 3.0 * t * t,
            3.0 * t * t,
        ],
    ]
}

/// A surface as a command describes it.
pub struct Surface {
    sides: [Side; 2],
    is_line: bool,
    is_points: bool,
    turns: bool,
    has_color: bool,
    has_texture: bool,
}

/// Vertices of strips.
pub struct Fine {
    /// One of `primitive`.
    pub primitive: u8,
    /// Their type.
    pub kind: u32,
    pub data: Vec<u8>,
    /// Bytes of a strip, and vertices.
    pub strip: usize,
    pub count: usize,
}

impl Surface {
    /// `None` if there are too few points for a patch.
    pub fn new(state: &State, value: u32, is_spline: bool) -> Option<Self> {
        let pieces = state.get(cmd::CURVE_PIECES);
        let ends = |at: u32| is_spline.then(|| [value >> at & 1 != 0, value >> at & 2 != 0]);
        let mut sides = [0, 1].map(|i| Side {
            points: (value >> (8 * i) & 0xFF) as usize,
            pieces: (pieces >> (8 * i) & 0x7F).max(1) as usize,
            ends: ends(16 + 2 * i),
        });
        if sides.iter().any(|side| side.patches() == 0) {
            return None;
        }
        while sides[0].fine() * sides[1].fine() > MOST && sides.iter().any(|side| side.pieces > 1) {
            for side in &mut sides {
                side.pieces = side.pieces.div_ceil(2);
            }
        }
        let primitive = state.get(cmd::CURVE_PRIMITIVE) & 3;
        let kind = state.get(cmd::VERTEX_TYPE);
        Some(Self {
            sides,
            is_line: primitive == 1,
            is_points: primitive > 1,
            turns: state.is_on(cmd::CURVE_FACE),
            // The kinds before the fourth do not exist.
            has_color: kind >> 2 & 7 >= 4,
            has_texture: kind & 3 != 0,
        })
    }

    /// Points that the program gives.
    pub fn points(value: u32) -> usize {
        ((value & 0xFF) * (value >> 8 & 0xFF)) as usize
    }

    /// Cuts the surface. There are as many points as it needs.
    pub fn cut(&self, points: &[Vertex], is_flat: bool) -> Fine {
        use crate::geometry::primitive::{LINE_STRIP, POINTS, STRIP};
        let [across, down] = self.sides;
        let points: Vec<Point> = points.iter().map(flatten).collect();
        let shares: Vec<Share> = (0..across.fine()).map(|i| across.share(i)).collect();
        let row = |number| self.row(&points, down.share(number), &shares);
        let mut data = Vec::new();
        let rows = down.fine();
        if self.is_points {
            (0..rows).for_each(|number| data.extend(row(number).concat()));
        } else {
            let mut above = row(0);
            for number in 1..rows {
                let below = row(number);
                for (a, b) in above.iter().zip(&below) {
                    data.extend_from_slice(a);
                    data.extend_from_slice(b);
                }
                above = below;
            }
        }
        let strips: RangeInclusive<usize> = if self.is_points { 1..=rows } else { 2..=rows };
        let strip = data.len() / strips.count().max(1);
        let size = if self.has_color { 36 } else { 32 };
        Fine {
            primitive: match (self.is_line, self.is_points) {
                (true, _) => LINE_STRIP,
                (_, true) => POINTS,
                _ => STRIP,
            },
            kind: FINE
                | if self.has_color { HAS_COLOR } else { 0 }
                | if is_flat { IS_FLAT } else { 0 },
            data,
            strip,
            count: strip / size,
        }
    }

    /// The vertices of one row of the finer grid.
    fn row(&self, points: &[Point], down: Share, across: &[Share]) -> Vec<Vec<u8>> {
        let wide = self.sides[0].points;
        // The four rows of points around it become one, and one with the ways down.
        let mix = |weights: &[f32; 4], column: usize| {
            let mut sum = [0.0; 9];
            for (i, weight) in weights.iter().enumerate() {
                let point = points[(down.first + i) * wide + column];
                add(&mut sum, &point, *weight);
            }
            sum
        };
        let line: Vec<Point> = (0..wide).map(|i| mix(&down.weights, i)).collect();
        let slopes: Vec<Point> = (0..wide).map(|i| mix(&down.slopes, i)).collect();
        let vertex = |share: &Share| {
            let sum = |points: &[Point], weights: &[f32; 4]| {
                let mut sum = [0.0; 9];
                for (point, weight) in points[share.first..].iter().zip(weights) {
                    add(&mut sum, point, *weight);
                }
                sum
            };
            let point = sum(&line, &share.weights);
            let [a, b, c, ..] = sum(&line, &share.slopes);
            let [d, e, f, ..] = sum(&slopes, &share.weights);
            let mut normal = [b * f - c * e, c * d - a * f, a * e - b * d];
            if self.turns {
                normal = normal.map(|value| -value);
            }
            let texture = if self.has_texture {
                [point[7], point[8]]
            } else {
                [share.along, down.along]
            };
            let mut bytes = Vec::with_capacity(36);
            push(&mut bytes, &texture);
            if self.has_color {
                bytes.extend([3, 4, 5, 6].map(|i| (point[i] + 0.5) as u8));
            }
            push(&mut bytes, &normal);
            push(&mut bytes, &point[..3]);
            bytes
        };
        across.iter().map(vertex).collect()
    }
}

fn push(bytes: &mut Vec<u8>, values: &[f32]) {
    for value in values {
        // What is not a number may have different bits on different computers.
        let value = if value.is_nan() { 0.0 } else { *value };
        bytes.extend(value.to_le_bytes());
    }
}

fn add(sum: &mut Point, point: &Point, weight: f32) {
    for (sum, value) in sum.iter_mut().zip(point) {
        *sum += value * weight;
    }
}

fn flatten(vertex: &Vertex) -> Point {
    let [x, y, z] = vertex.position;
    let [r, g, b, a] = vertex.color.unwrap_or(0).to_le_bytes().map(f32::from);
    let [s, t] = vertex.texture;
    [x, y, z, r, g, b, a, s, t]
}
