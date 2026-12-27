//! Sorts the shapes of a pass into tiles of the picture.

use super::scene::{Corner, Pass, Shape};

pub const TILE: i32 = 16;

/// A shape as the shader reads it.
#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct Prepared {
    kind: u32,
    look: u32,
    corner: u32,
    low: u32,
    high: u32,
    rests: u32,
    area: f32,
    edges: [i32; 9],
}

pub const PREPARED_WORDS: usize = 16;

/// The lists of all passes of a scene.
#[derive(Default)]
pub struct Bins {
    pub shapes: Vec<Prepared>,
    /// Four words a tile, for all passes one after the other.
    pub tiles: Vec<[u32; 4]>,
    pub entries: Vec<u32>,
    counts: Vec<u32>,
    ranges: Vec<[i32; 4]>,
}

/// Where a pass has its tiles.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Tiles {
    pub first: u32,
    pub count: u32,
}

impl Bins {
    pub fn clear(&mut self) {
        self.shapes.clear();
        self.tiles.clear();
        self.entries.clear();
    }

    pub fn add(&mut self, pass: &Pass, corners: &[Corner]) -> Tiles {
        let first_shape = self.shapes.len();
        self.ranges.clear();
        for run in &pass.runs {
            for i in 0..run.count {
                let at = (run.first + i * 3) as usize;
                let Some([a, b, c]) = corners.get(at..at + 3).and_then(|c| c.first_chunk::<3>())
                else {
                    break;
                };
                let (shape, range) = prepare(run.shape, [a, b, c], run.scissor);
                if range[0] >= range[2] || range[1] >= range[3] {
                    continue;
                }
                self.ranges.push(range);
                self.shapes.push(Prepared {
                    look: run.look,
                    corner: at as u32,
                    ..shape
                });
            }
        }
        let first = self.tiles.len() as u32;
        let Some(all) = self.ranges.iter().copied().reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        }) else {
            return Tiles { first, count: 0 };
        };
        let (left, top) = (all[0] / TILE, all[1] / TILE);
        let (columns, rows) = (
            (all[2] - 1) / TILE - left + 1,
            (all[3] - 1) / TILE - top + 1,
        );
        self.counts.clear();
        self.counts.resize((columns * rows) as usize, 0);

        let shapes = &self.shapes[first_shape..];
        let visit = |to: &mut dyn FnMut(usize, u32)| {
            for (i, (shape, range)) in shapes.iter().zip(&self.ranges).enumerate() {
                for row in range[1] / TILE..=(range[3] - 1) / TILE {
                    for column in range[0] / TILE..=(range[2] - 1) / TILE {
                        if shape.kind != 0 || shape.meets(column * TILE, row * TILE) {
                            let tile = (row - top) * columns + column - left;
                            to(tile as usize, (first_shape + i) as u32);
                        }
                    }
                }
            }
        };
        let counts = &mut self.counts;
        visit(&mut |tile, _| counts[tile] += 1);
        let mut next = self.entries.len() as u32;
        for (tile, count) in self.counts.iter_mut().enumerate() {
            let (x, y) = (tile as i32 % columns + left, tile as i32 / columns + top);
            let number = *count;
            // From here on the place of the tile's next entry.
            *count = next;
            if number > 0 {
                self.tiles.push([(x | y << 16) as u32, next, number, 0]);
                next += number;
            }
        }
        self.entries.resize(next as usize, 0);
        let (counts, entries) = (&mut self.counts, &mut self.entries);
        visit(&mut |tile, shape| {
            entries[counts[tile] as usize] = shape;
            counts[tile] += 1;
        });
        Tiles {
            first,
            count: self.tiles.len() as u32 - first,
        }
    }
}

impl Prepared {
    pub fn words(&self) -> [u32; PREPARED_WORDS] {
        let mut words = [0; PREPARED_WORDS];
        words[..7].copy_from_slice(&[
            self.kind,
            self.look,
            self.corner,
            self.low,
            self.high,
            self.rests,
            self.area.to_bits(),
        ]);
        for (word, edge) in words[7..].iter_mut().zip(self.edges) {
            *word = edge as u32;
        }
        words
    }

    /// Whether a triangle may cover a pixel of a tile.
    fn meets(&self, x: i32, y: i32) -> bool {
        self.edges
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .all(|(i, edge)| {
                // The corner of the tile that is furthest inside.
                let x = if edge[0] > 0 { x + TILE - 1 } else { x };
                let y = if edge[1] > 0 { y + TILE - 1 } else { y };
                x * edge[0] + y * edge[1] - edge[2] >= (self.rests >> (12 + i) & 1) as i32
            })
    }
}

/// Edges, and the rectangle of pixels: left, top, right, bottom, the last two not in it.
fn prepare(shape: Shape, corners: [&Corner; 3], cut: [i32; 4]) -> (Prepared, [i32; 4]) {
    let [a, b, c] = corners;
    let (x0, x1) = (a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x));
    let (y0, y1) = (a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y));
    let mut range = [
        (x0 + 15) >> 4,
        (y0 + 15) >> 4,
        (x1 + 15) >> 4,
        (y1 + 15) >> 4,
    ];
    if matches!(shape, Shape::Line | Shape::Point) {
        range = [range[0] - 1, range[1] - 1, range[2] + 1, range[3] + 1];
    }
    let range = [
        range[0].max(cut[0]).max(0),
        range[1].max(cut[1]).max(0),
        range[2].min(cut[2] + 1),
        range[3].min(cut[3] + 1),
    ];
    let mut out = Prepared {
        kind: match shape {
            Shape::Triangle => 0,
            Shape::Sprite => 1,
            Shape::Line => 2,
            Shape::Point => 3,
        },
        low: (range[0] & 0xFFFF | range[1] << 16) as u32,
        high: (range[2] & 0xFFFF | range[3] << 16) as u32,
        ..Prepared::default()
    };
    if shape != Shape::Triangle {
        return (out, range);
    }
    let area =
        i64::from(b.x - a.x) * i64::from(c.y - a.y) - i64::from(c.x - a.x) * i64::from(b.y - a.y);
    let turn = area.signum();
    out.area = 1.0 / area.abs() as f32;
    for (i, (from, to)) in [(b, c), (c, a), (a, b)].into_iter().enumerate() {
        let dx = i64::from(to.x - from.x) * turn;
        let dy = i64::from(to.y - from.y) * turn;
        let constant = dx * i64::from(from.y) - dy * i64::from(from.x);
        let (whole, rest) = (constant >> 4, (constant & 15) as u32);
        // Pixels on the left and the upper edges belong to the triangle.
        let own = dy < 0 || dy == 0 && dx > 0;
        out.edges[i * 3] = -dy as i32;
        out.edges[i * 3 + 1] = dx as i32;
        out.edges[i * 3 + 2] = whole as i32;
        out.rests |= rest << (i * 4) | u32::from(rest > 0 || !own) << (12 + i);
    }
    (out, range)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corner(x: i32, y: i32) -> Corner {
        Corner {
            x,
            y,
            ..Corner::default()
        }
    }

    fn covers(shape: &Prepared, x: i32, y: i32) -> bool {
        shape
            .edges
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .all(|(i, edge)| {
                x * edge[0] + y * edge[1] - edge[2] >= (shape.rests >> (12 + i) & 1) as i32
            })
    }

    #[test]
    fn neighbours_share_no_pixel_and_leave_none() {
        let cut = [0, 0, 99, 99];
        for (dx, dy) in [(0, 0), (3, 5), (8, 8), (15, 1)] {
            let square =
                [(16, 16), (400, 32), (416, 480), (0, 448)].map(|(x, y)| corner(x + dx, y + dy));
            let [a, b, c, d] = &square;
            let middle = corner(200 + dy, 240 + dx);
            let shapes = [(a, b), (b, c), (c, d), (d, a)]
                .map(|(from, to)| prepare(Shape::Triangle, [from, to, &middle], cut).0);
            let halves = [[a, b, c], [a, c, d]].map(|s| prepare(Shape::Triangle, s, cut).0);
            for y in 0..40 {
                for x in 0..40 {
                    let count = |shapes: &[Prepared]| {
                        shapes.iter().filter(|shape| covers(shape, x, y)).count()
                    };
                    assert!(count(&shapes) < 2);
                    assert_eq!(count(&shapes), count(&halves), "{x} {y}");
                }
            }
        }
    }

    #[test]
    fn tiles_have_every_pixel() {
        let cut = [0, 0, 639, 447];
        let corners = [corner(100, 90), corner(5000, 700), corner(900, 6000)];
        let pass = Pass {
            runs: vec![crate::gs::scene::Run {
                shape: Shape::Triangle,
                look: 0,
                first: 0,
                count: 1,
                scissor: cut,
            }],
            ..Pass::default()
        };
        let mut bins = Bins::default();
        bins.add(&pass, &corners);
        for y in 0..448 {
            for x in 0..640 {
                if covers(&bins.shapes[0], x, y) {
                    let tile = ((x / TILE) | ((y / TILE) << 16)) as u32;
                    assert!(bins.tiles.iter().any(|t| t[0] == tile), "{x} {y}");
                }
            }
        }
        assert!(bins.tiles.len() < 40 * 28 / 2);
    }
}
