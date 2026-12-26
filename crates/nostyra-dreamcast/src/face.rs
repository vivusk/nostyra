//! A triangle on its way to the dots of one tile: which dots it covers, and how far away
//! it is there.

// Loops over the lanes of several arrays read better with a number.
#![allow(clippy::needless_range_loop)]

use crate::scene::Scene;
use crate::vram::word;

/// Dots along one side of a tile.
pub const SIDE: usize = 32;
/// Dots that are worked on together.
pub const LANES: usize = 8;
/// Such groups in a tile: four in each row.
pub const BLOCKS: usize = SIDE * SIDE / LANES;

/// The numbers of the lanes, to be multiplied. A compiler that knows them makes something else
/// of every lane, and then it finds no vector instructions for all of them any more. So it must
/// not know them: [`Steps::new`] hides them.
#[derive(Clone, Copy)]
pub struct Steps {
    whole: [i32; LANES],
    real: [f32; LANES],
}

impl Steps {
    pub fn new() -> Self {
        std::hint::black_box(Self {
            whole: [0, 1, 2, 3, 4, 5, 6, 7],
            real: [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
        })
    }
}

/// Steps per dot for corners.
const FINE: f32 = 64.0;
/// Limits that keep all sums within 32 bits.
const LONGEST: i64 = 1 << 17;
const FARTHEST: i64 = 1 << 29;

/// A value that changes evenly over the screen: at the centre of the tile's first dot, and
/// what one dot to the right or down adds.
#[derive(Clone, Copy, Default, Debug)]
pub struct Plane {
    pub at: f32,
    pub right: f32,
    pub down: f32,
}

impl Plane {
    /// Its values in a group of dots.
    #[inline(always)]
    pub fn lanes(&self, block: usize, steps: &Steps) -> [f32; LANES] {
        let (x, y) = ((block % 4 * LANES) as f32, (block / 4) as f32);
        let first = self.at + self.down * y + self.right * x;
        let mut lanes = [0.0; LANES];
        for lane in 0..LANES {
            lanes[lane] = steps.real[lane] * self.right + first;
        }
        lanes
    }
}

/// Corners as they are on the screen, and what turns values there into a [`Plane`].
#[derive(Clone, Copy, Default, Debug)]
pub struct Frame {
    first: [f32; 2],
    a: [f32; 2],
    b: [f32; 2],
    per_area: f32,
}

impl Frame {
    /// `None` if the corners lie on one line. The tile begins at `x`, `y`.
    fn new(corners: &[[f32; 2]; 3], x: f32, y: f32) -> Option<Self> {
        let [first, second, third] = corners;
        let a = [second[0] - first[0], second[1] - first[1]];
        let b = [third[0] - first[0], third[1] - first[1]];
        let per_area = 1.0 / (a[0] * b[1] - b[0] * a[1]);
        per_area.is_finite().then_some(Self {
            first: [x + 0.5 - first[0], y + 0.5 - first[1]],
            a,
            b,
            per_area,
        })
    }

    #[inline(always)]
    pub fn plane(&self, [first, second, third]: [f32; 3]) -> Plane {
        let (a, b) = (second - first, third - first);
        let right = (a * self.b[1] - b * self.a[1]) * self.per_area;
        let down = (b * self.a[0] - a * self.b[0]) * self.per_area;
        Plane {
            at: first + right * self.first[0] + down * self.first[1],
            right,
            down,
        }
    }
}

/// What belongs to a triangle besides its outline.
#[derive(Clone, Copy, Debug)]
pub struct Face {
    /// The three words in front of its corners: depth, colour, texture.
    pub words: [u32; 3],
    /// Where its corners are in video memory.
    pub corners: [u32; 3],
    pub frame: Frame,
    pub depth: Plane,
    /// How far away its middle is.
    pub middle: f32,
    /// Its number among those that are prepared for colours.
    pub paint: u32,
}

/// Not prepared yet.
pub const NO_PAINT: u32 = u32::MAX;

/// One side: at least 0 for dots inside.
#[derive(Clone, Copy, Default)]
struct Edge {
    at: i32,
    right: i32,
    down: i32,
}

/// Both halves of a quad, or one triangle.
pub type Outlines = [Option<Outline>; 2];

/// The dots that a triangle may cover: rows and groups in them, with the last one.
pub struct Outline {
    edges: [Edge; 3],
    rows: [usize; 2],
    columns: [usize; 2],
}

/// Corners in fine steps from the tile's first dot.
type Fine = [[i64; 2]; 3];

impl Outline {
    /// `area` is twice the area, with a sign for its direction. `None` without any dot.
    #[inline(always)]
    fn new(corners: &Fine, area: i64) -> Option<Self> {
        let limits = |axis: usize| {
            let [a, b, c] = [corners[0][axis], corners[1][axis], corners[2][axis]];
            // The centres of the first and the last dot that could be inside.
            let first = (a.min(b).min(c) + 31) >> 6;
            let last = (a.max(b).max(c) - 32) >> 6;
            (first.max(0), last.min(SIDE as i64 - 1))
        };
        let ((left, right), (top, bottom)) = (limits(0), limits(1));
        if left > right || top > bottom {
            return None;
        }
        let edge = |from: [i64; 2], to: [i64; 2]| {
            let (from, to) = if area > 0 { (from, to) } else { (to, from) };
            let (mut x, mut y) = (to[0] - from[0], to[1] - from[1]);
            let at = x * (32 - from[1]) - y * (32 - from[0]);
            // A dot right on a side belongs to one of the two triangles there.
            let is_inside = y < 0 || (y == 0 && x > 0);
            let mut at = at - i64::from(!is_inside);
            while x.abs().max(y.abs()) > LONGEST {
                (x, y, at) = (x / 2, y / 2, at / 2);
            }
            Edge {
                at: at.clamp(-FARTHEST, FARTHEST) as i32,
                right: (-y * 64) as i32,
                down: (x * 64) as i32,
            }
        };
        let [a, b, c] = *corners;
        Some(Self {
            edges: [edge(a, b), edge(b, c), edge(c, a)],
            rows: [top as usize, bottom as usize],
            columns: [left as usize / LANES, right as usize / LANES],
        })
    }

    /// Calls `draw` for each group of dots, with a number per dot that is negative outside.
    #[inline(always)]
    pub fn for_each(&self, by: &Steps, mut draw: impl FnMut(usize, &[i32; LANES])) {
        // What each dot of a group adds, and the largest of that.
        let mut steps = [[0; LANES]; 3];
        for (steps, edge) in steps.iter_mut().zip(&self.edges) {
            for lane in 0..LANES {
                steps[lane] = by.whole[lane] * edge.right;
            }
        }
        let most = self.edges.map(|edge| (edge.right * 7).max(0));
        for y in self.rows[0]..=self.rows[1] {
            let row = self.edges.map(|edge| edge.at + edge.down * y as i32);
            for column in self.columns[0]..=self.columns[1] {
                let mut first = row;
                let mut nearest = 0;
                for i in 0..3 {
                    first[i] += self.edges[i].right * (column * LANES) as i32;
                    nearest |= first[i] + most[i];
                }
                // All dots are outside of the same edge.
                if nearest < 0 {
                    continue;
                }
                let mut outside = [0; LANES];
                for lane in 0..LANES {
                    outside[lane] = (steps[0][lane] + first[0])
                        | (steps[1][lane] + first[1])
                        | (steps[2][lane] + first[2]);
                }
                draw(y * 4 + column, &outside);
            }
        }
    }
}

/// Twice the area, above zero if the corners go around clockwise. `None` if it is not to be
/// seen from there: 2 hides what goes around the other way ("cull if negative"), 3 the rest.
#[inline(always)]
fn visible_area(first_word: u32, corners: &Fine) -> Option<i64> {
    let [a, b, c] = corners;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    let is_hidden = match first_word >> 27 & 3 {
        2 => area < 0,
        3 => area > 0,
        _ => false,
    };
    (area != 0 && !is_hidden).then_some(area)
}

/// Reads triangles for one tile.
pub struct Reader<'a> {
    pub scene: &'a Scene,
    /// The tile's first dot.
    pub x: f32,
    pub y: f32,
    /// Where the polygons are.
    pub base: u32,
}

impl Reader<'_> {
    #[inline(always)]
    fn number(&self, at: u32) -> f32 {
        f32::from_bits(word(&self.scene.vram, at))
    }

    #[inline(always)]
    fn fine(&self, at: u32) -> ([f32; 2], [i64; 2]) {
        let place = [self.number(at), self.number(at + 4)];
        // Whatever is no number or too large ends at a limit.
        let fine = |value: f32, start: f32| i64::from(((value - start) * FINE) as i32);
        (place, [fine(place[0], self.x), fine(place[1], self.y)])
    }

    /// The triangle with corners at these places. `None` if no dot of the tile can see it.
    #[inline(always)]
    pub fn read(&self, words: [u32; 3], corners: [u32; 3]) -> Option<(Face, Outline)> {
        let [a, b, c] = corners.map(|at| self.fine(at));
        let fine = [a.1, b.1, c.1];
        let area = visible_area(words[0], &fine)?;
        let outline = Outline::new(&fine, area)?;
        let face = self.face(words, corners, [a.0, b.0, c.0])?;
        Some((face, outline))
    }

    /// Four corners, one after the other around it: two triangles with one face.
    pub fn quad(
        &self,
        words: [u32; 3],
        corners: [u32; 3],
        stride: u32,
    ) -> Option<(Face, Outlines)> {
        let [a, b, c] = corners.map(|at| self.fine(at));
        let d = self.fine(corners[2] + stride);
        let outlines = [[a.1, b.1, c.1], [c.1, d.1, a.1]]
            .map(|fine| Outline::new(&fine, visible_area(words[0], &fine)?));
        if outlines.iter().all(Option::is_none) {
            return None;
        }
        Some((self.face(words, corners, [a.0, b.0, c.0])?, outlines))
    }

    fn face(&self, words: [u32; 3], corners: [u32; 3], places: [[f32; 2]; 3]) -> Option<Face> {
        let frame = Frame::new(&places, self.x, self.y)?;
        let depths = corners.map(|at| self.number(at + 8));
        let middle = (depths[0] + depths[1] + depths[2]) / 3.0;
        Some(Face {
            words,
            corners,
            frame,
            depth: frame.plane(depths),
            // Faces are sorted by it, and computers do not agree on the sign of what is no number.
            middle: if middle.is_nan() {
                f32::INFINITY
            } else {
                middle
            },
            paint: NO_PAINT,
        })
    }

    /// The words in front of corners.
    #[inline(always)]
    pub fn words(&self, at: u32) -> [u32; 3] {
        [0, 4, 8].map(|offset| word(&self.scene.vram, at + offset))
    }

    /// What is behind everything. It has no outline.
    pub fn background(&self, tag: u32, depth: f32) -> Face {
        let at = self.base.wrapping_add((tag >> 3 & 0x1F_FFFF) * 4);
        let stride = (3 + (tag >> 24 & 7)) * 4;
        let words = self.words(at);
        let corners = [0, 1, 2].map(|i| at + 12 + (i + (tag & 7)) * stride);
        let places = corners.map(|at| [self.number(at), self.number(at + 4)]);
        let mut face = self.face(words, corners, places).unwrap_or(Face {
            words,
            corners,
            frame: Frame::default(),
            depth: Plane::default(),
            middle: 0.0,
            paint: NO_PAINT,
        });
        // Also if it is not a number.
        if face.depth.at.is_nan() || face.depth.at <= 0.0 {
            face.depth = Plane {
                at: if depth > 0.0 { depth } else { 1.0 },
                ..Plane::default()
            };
        }
        face
    }
}

#[cfg(test)]
mod tests {
    use super::visible_area;

    /// Flycast hides the same ones; a program of our own cannot show a wrong direction.
    #[test]
    fn hidden_sides_follow_the_direction_of_the_corners() {
        // On the screen y grows downwards: right, then down is clockwise.
        let clockwise = [[0, 0], [16, 0], [16, 16]];
        let other = [[0, 0], [16, 16], [16, 0]];
        let is_seen = |mode: u32, corners| visible_area(mode << 27, corners).is_some();
        assert_eq!(
            [0, 1, 2, 3].map(|mode| is_seen(mode, &clockwise)),
            [true, true, true, false]
        );
        assert_eq!(
            [0, 1, 2, 3].map(|mode| is_seen(mode, &other)),
            [true, true, false, true]
        );
        assert!(!is_seen(0, &[[0, 0], [16, 16], [32, 32]]));
    }
}
