//! A triangle on its way to the dots of one tile: which dots it covers, and how far away
//! it is there.

pub use crate::lanes::LANES;
use crate::lanes::{Reals, Words};
use crate::scene::Scene;
use crate::vram::word;

/// Dots along one side of a tile.
pub const SIDE: usize = 32;
/// Groups of dots in a tile: four in each row.
pub const BLOCKS: usize = SIDE * SIDE / LANES;

/// Steps per dot for corners.
const FINE: f32 = 64.0;
/// Limits that keep all sums within 32 bits.
const LONGEST: i64 = 1 << 17;
const FARTHEST: i64 = 1 << 29;
const MOST_FINE: i32 = 1 << 29;

/// A value that changes evenly over the screen: at the centre of the tile's first dot, and
/// what one dot to the right or down adds.
#[derive(Clone, Copy, Default, Debug)]
pub struct Plane {
    pub at: f32,
    pub right: f32,
    pub down: f32,
}

impl Plane {
    /// Its value at the first dot of a group.
    #[inline(always)]
    fn first(&self, block: usize) -> f32 {
        let (x, y) = ((block % 4 * LANES) as f32, (block / 4) as f32);
        self.at + self.down * y + self.right * x
    }

    /// Its values in a group of dots.
    #[inline(always)]
    pub fn lanes(&self, block: usize) -> Reals {
        Reals::multiples(self.right) + Reals::all(self.first(block))
    }

    /// The same as [`Self::lanes`] for many groups.
    #[inline(always)]
    pub fn all_lanes(self) -> impl Fn(usize) -> Reals {
        let steps = Reals::multiples(self.right);
        move |block| steps + Reals::all(self.first(block))
    }

    /// The one in the middle of a group.
    #[inline(always)]
    pub fn middle(&self, block: usize) -> f32 {
        (LANES / 2) as f32 * self.right + self.first(block)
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
    /// What happens to its colours inside of a volume.
    pub inside: Inside,
    /// Its numbers among those that are prepared for colours: outside and inside of volumes.
    pub paints: [u32; 2],
}

/// What a volume does to the dots of a triangle that are inside of it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Inside {
    Same,
    /// The same colours, times a number that all triangles share.
    Darker,
    /// Colours of its own: where its two words are, and how many words of each corner to skip.
    Own(u32, u32),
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
                // Its neighbour has -1 - `at` here, and still has to after this.
                (x, y, at) = (x / 2, y / 2, at >> 1);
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

    /// Groups of dots that [`Self::for_each`] looks at.
    pub fn groups(&self) -> u32 {
        let count = |[first, last]: [usize; 2]| (last - first + 1) as u32;
        count(self.rows) * count(self.columns)
    }

    /// The rows of a column of groups in which a dot may be inside, without the last one. It may
    /// be a row too many, which costs less than to be exact.
    #[inline(always)]
    fn rows_of(&self, column: usize, per_row: &[f32; 3]) -> [usize; 2] {
        let (mut top, mut bottom) = (self.rows[0] as f32, self.rows[1] as f32);
        for (edge, per_row) in self.edges.iter().zip(per_row) {
            // The dot that is the farthest inside, in the tile's first row.
            let x = (column * LANES) as i32;
            let first = edge.at + edge.right * x + (edge.right * 7).max(0);
            // Where this edge crosses the column: infinitely far away if it is level, unless it
            // is right there.
            let row = -(first as f32) * per_row;
            let (from, to) = if edge.down > 0 {
                (row, bottom)
            } else if edge.down < 0 {
                (top, row + 0.01)
            } else {
                (top, if first < 0 { -1.0 } else { bottom })
            };
            top = if from > top { from } else { top };
            bottom = if to < bottom { to } else { bottom };
        }
        // No row at all if the edges leave nothing between them.
        [top as usize, (bottom + 1.0) as usize]
    }

    /// Calls `draw` for each group of dots around it, with a number per dot that is negative
    /// outside. Some of them have no dot inside: computers mostly guess wrong which ones, so
    /// that it is for `draw` to decide whether to look.
    #[inline(always)]
    pub fn for_each(&self, mut draw: impl FnMut(usize, Words)) {
        let steps = self.edges.map(|edge| Words::multiples(edge.right));
        let down = self.edges.map(|edge| Words::all(edge.down));
        let per_row = self.edges.map(|edge| 1.0 / edge.down as f32);
        for column in self.columns[0]..=self.columns[1] {
            let [top, end] = self.rows_of(column, &per_row);
            if top >= end {
                continue;
            }
            let mut now = [0, 1, 2].map(|i| {
                let edge = &self.edges[i];
                let x = (column * LANES) as i32;
                steps[i] + Words::all(edge.at + edge.down * top as i32 + edge.right * x)
            });
            for y in top..end {
                draw((y * 4 + column) % BLOCKS, now[0] | now[1] | now[2]);
                for (now, down) in now.iter_mut().zip(down) {
                    *now = *now + down;
                }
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

/// A place in fine steps from the tile's first dot. Whatever is no number or too large ends at a
/// limit, so that areas fit into 64 bits.
#[inline(always)]
fn fine(value: f32, start: f32) -> i64 {
    i64::from((((value - start) * FINE) as i32).clamp(-MOST_FINE, MOST_FINE))
}

/// Reads triangles for one tile.
pub struct Reader<'a> {
    pub scene: &'a Scene,
    /// The tile's first dot.
    pub x: f32,
    pub y: f32,
    /// Where the polygons are.
    pub base: u32,
    /// Volumes make things darker, for the whole picture, instead of giving them other colours.
    pub is_darker: bool,
}

impl Reader<'_> {
    #[inline(always)]
    fn number(&self, at: u32) -> f32 {
        f32::from_bits(word(&self.scene.vram, at))
    }

    #[inline(always)]
    fn fine(&self, at: u32) -> ([f32; 2], [i64; 2]) {
        let place = [self.number(at), self.number(at + 4)];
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
            inside: Inside::Same,
            paints: [NO_PAINT; 2],
        })
    }

    /// The words in front of corners.
    #[inline(always)]
    pub fn words(&self, at: u32) -> [u32; 3] {
        [0, 4, 8].map(|offset| word(&self.scene.vram, at + offset))
    }

    /// How polygons whose shadow bit is `is_shaded` lie in memory, with `skip` words of a corner
    /// behind its position: the bytes in front of the corners, those from one corner to the
    /// next, and what volumes do.
    #[inline(always)]
    pub fn layout(&self, start: u32, is_shaded: bool, skip: u32) -> (u32, u32, Inside) {
        let single = (12, (3 + skip) * 4);
        if !is_shaded {
            (single.0, single.1, Inside::Same)
        } else if self.is_darker {
            (single.0, single.1, Inside::Darker)
        } else {
            (20, (3 + 2 * skip) * 4, Inside::Own(start + 12, skip))
        }
    }

    /// What is behind everything. It has no outline.
    pub fn background(&self, tag: u32, depth: f32) -> Face {
        let at = self.base.wrapping_add((tag >> 3 & 0x1F_FFFF) * 4);
        let (head, stride, inside) = self.layout(at, tag >> 27 & 1 != 0, tag >> 24 & 7);
        let words = self.words(at);
        let corners = [0, 1, 2].map(|i| at + head + (i + (tag & 7)) * stride);
        let places = corners.map(|at| [self.number(at), self.number(at + 4)]);
        let mut face = self.face(words, corners, places).unwrap_or(Face {
            words,
            corners,
            frame: Frame::default(),
            depth: Plane::default(),
            middle: 0.0,
            inside,
            paints: [NO_PAINT; 2],
        });
        face.inside = inside;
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
    use super::{fine, visible_area, Outline, BLOCKS, LANES, SIDE};

    /// Only builds that check sums would stop.
    #[test]
    fn no_corner_is_too_far_away() {
        let ends = [f32::MIN, -1e9, 0.0, 1e9, f32::MAX, f32::NAN].map(|end| fine(end, 31.0 * 32.0));
        let places: Vec<[i64; 2]> = ends
            .iter()
            .flat_map(|&x| ends.iter().map(move |&y| [x, y]))
            .collect();
        for &a in &places {
            for &b in &places {
                for &c in &places {
                    if let Some(area) = visible_area(0, &[a, b, c]) {
                        Outline::new(&[a, b, c], area);
                    }
                }
            }
        }
    }

    /// Rows are left out before anyone looks at their dots. None may have one inside.
    #[test]
    fn no_dot_inside_is_left_out() {
        let mut seed = 1_u64;
        let mut next = |range: i64| {
            seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
            (seed >> 33) as i64 % (2 * range + 1) - range
        };
        let mut covered = 0;
        for round in 0..20_000 {
            // From small ones to those that reach far beyond the tile, and some level sides.
            let range = [200, 2500, 40_000, 1 << 29][round % 4];
            let mut corners = [(); 3].map(|()| [1024 + next(range), 1024 + next(range)]);
            if round % 5 == 0 {
                corners[1][1] = corners[0][1];
            }
            let Some(area) = visible_area(0, &corners) else {
                continue;
            };
            let Some(outline) = Outline::new(&corners, area) else {
                continue;
            };
            let mut found = [0; BLOCKS];
            outline.for_each(|block, outside| found[block] = outside.is_positive().lanes());
            for (dot, lanes) in (0..SIDE * SIDE).map(|dot| (dot, found[dot / LANES])) {
                let (x, y) = ((dot % SIDE) as i32, (dot / SIDE) as i32);
                let is_inside = outline
                    .edges
                    .iter()
                    .all(|edge| edge.at + edge.right * x + edge.down * y >= 0);
                assert_eq!(
                    lanes >> (dot % LANES) & 1 != 0,
                    is_inside,
                    "{corners:?} {x} {y}"
                );
                covered += u32::from(is_inside);
            }
        }
        assert!(covered > 1_000_000);
    }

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
