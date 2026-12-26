//! Goes down the sides of a polygon, and draws the lines between them.

use std::cmp::Ordering;

use crate::gx_polygon::{Polygon, Vertex};
use crate::raster_band::Band;
use crate::raster_span::{divide, Draw, End, Paint, Pixel, Row, COVERAGE, EDGE, FRESH};
use crate::video::WIDTH;

/// One side of a polygon, from line to line.
struct Side<'a> {
    corners: &'a [&'a Vertex],
    /// Forwards or backwards through the corners.
    step: usize,
    from: usize,
    to: usize,
    /// Where the edge starts, where it is now and how far it goes in a line, with `BITS`
    /// fraction bits.
    start: i32,
    x: i32,
    slope: i32,
    lean: Lean,
    left: usize,
}

/// Fraction bits of the place of a side. The console divides by the height first, so that
/// slopes are always a little too small.
const BITS: u32 = 18;
const HALF: i32 = 1 << (BITS - 1);

/// The way a side goes from line to line.
#[derive(Clone, Copy, PartialEq)]
enum Lean {
    Upright,
    /// By less than a pixel.
    Steep,
    /// By exactly a pixel.
    Even,
    /// By more than a pixel to the left or to the right.
    FlatLeft,
    FlatRight,
}

impl<'a> Side<'a> {
    fn new(corners: &'a [&'a Vertex], top: usize, step: usize) -> Self {
        let mut side = Self {
            corners,
            step,
            from: top,
            to: top,
            start: 0,
            x: 0,
            slope: 0,
            lean: Lean::Upright,
            left: corners.len(),
        };
        side.go_on(corners[top].y);
        side
    }

    /// Goes down to a line, along the edge that crosses it.
    fn go_on(&mut self, line: i16) {
        while self.corners[self.to].y <= line && self.left > 0 {
            self.left -= 1;
            self.from = self.to;
            self.to = (self.to + self.step) % self.corners.len();
            let (a, b) = (self.corners[self.from], self.corners[self.to]);
            let height = i32::from(b.y - a.y);
            let width = i32::from(b.x - a.x);
            // Leftwards a side starts within the pixel before the corner.
            self.start = (i32::from(a.x) << BITS) - i32::from(width < 0);
            self.slope = if height > 0 {
                width * ((1 << BITS) / height)
            } else {
                0
            };
            self.lean = match width.abs().cmp(&height) {
                _ if width == 0 => Lean::Upright,
                Ordering::Less => Lean::Steep,
                Ordering::Equal => Lean::Even,
                _ if width < 0 => Lean::FlatLeft,
                _ => Lean::FlatRight,
            };
        }
        let lines = i32::from(line) - i32::from(self.corners[self.from].y);
        self.x = self.start.wrapping_add(self.slope.wrapping_mul(lines));
    }

    /// The values where the side leaves a line, which is at `pixel`.
    fn end(&self, line: i16, pixel: i32, w_shift: u32) -> End {
        let (a, b) = (self.corners[self.from], self.corners[self.to]);
        // The console goes along the longer way.
        let (at, length) = match self.lean {
            Lean::FlatLeft | Lean::FlatRight => (
                (pixel - i32::from(a.x)).unsigned_abs(),
                i32::from(b.x - a.x).unsigned_abs(),
            ),
            // The last side goes up if the state was damaged.
            _ => (
                i32::from(line - a.y).max(0) as u32,
                i32::from(b.y - a.y).max(0) as u32,
            ),
        };
        let length = length.max(1);
        let at = at.min(length);
        let (wa, wb) = (a.w >> w_shift, b.w >> w_shift);
        let (near, far) = (u64::from(at * wa), u64::from((length - at) * wb));
        let is_linear = wa == wb;
        let factor = if is_linear {
            0
        } else {
            ((near << 9) / (near + far).max(1)) as i32
        };
        let mix = |a: i32, b: i32| {
            let step = if is_linear {
                divide((b - a) * at as i32, length as usize)
            } else {
                ((b - a) * factor) >> 9
            };
            a + step
        };
        let z = i64::from(b.z as i32 - a.z as i32) * i64::from(at) / i64::from(length);
        let color = |i: usize| mix(a.color[i].into(), b.color[i].into());
        let texture = |i: usize| mix(a.texture[i].into(), b.texture[i].into());
        End {
            w: mix(wa as i32, wb as i32).max(0) as u32,
            z: a.z as i32 + z as i32,
            values: [color(0), color(1), color(2), texture(0), texture(1)],
        }
    }
}

/// Whether all corners lie at no more than two places.
fn is_line(corners: &[&Vertex]) -> bool {
    let place = |corner: &Vertex| (corner.x, corner.y);
    let first = place(corners[0]);
    let mut others = corners.iter().map(|corner| place(corner));
    let second = others.find(|&other| other != first);
    others.all(|other| other == first || Some(other) == second)
}

fn has_level_bottom(corners: &[&Vertex], bottom: i16) -> bool {
    let last = corners.len() - 1;
    let is_low = |i: usize| corners[i].y == bottom;
    is_low(0) && is_low(last) || (0..last).any(|i| is_low(i) && is_low(i + 1))
}

/// How the borders of a polygon are drawn.
#[derive(Clone, Copy)]
pub struct Style {
    pub is_frame: bool,
    /// They let through what lies behind.
    pub smooths: bool,
    /// They may be coloured later.
    pub marks: bool,
    /// The pixels on the right border belong to it.
    pub is_full: bool,
}

/// The pixels of a line that a side goes through, and how much of them lies to its left.
#[derive(Clone, Copy)]
struct Crossing {
    from: i32,
    to: i32,
    /// With `BITS` fraction bits.
    x: [i32; 2],
    is_right: bool,
}

impl Crossing {
    fn new(side: &Side<'_>, is_right: bool) -> Self {
        let (x, next) = (side.x, side.x.saturating_add(side.slope));
        let (from, to) = match side.lean {
            Lean::Upright if is_right => ((x >> BITS) - 1, x >> BITS),
            Lean::Upright | Lean::Steep => (x >> BITS, (x >> BITS) + 1),
            // From pixel to pixel, through the middle of each.
            _ => {
                let [from, to] = [x.min(next), x.max(next)].map(|x| x.saturating_add(HALF) >> BITS);
                (from, to.max(from + 1))
            }
        };
        Self {
            from: from.clamp(0, WIDTH as i32),
            to: to.clamp(0, WIDTH as i32),
            x: [x, next],
            is_right,
        }
    }

    /// How much of a pixel lies within the polygon, from 0 to 31.
    fn inside(&self, pixel: i32) -> i32 {
        let [low, high] = [self.x[0].min(self.x[1]), self.x[0].max(self.x[1])];
        let width = high - low;
        // The part to the right of a flat side, or to the left of a steep one.
        let (part, is_right) = if width > 1 << BITS {
            let into = (pixel << BITS) + HALF - low;
            (i64::from(into) * 32 / i64::from(width), self.is_right)
        } else {
            let part = (low + width / 2 - (pixel << BITS)) >> (BITS - 5);
            (part.into(), !self.is_right)
        };
        let part = part.clamp(0, 31) as i32;
        if is_right {
            31 - part
        } else {
            part
        }
    }
}

impl Band {
    pub fn fill(
        &mut self,
        corners: &[&Vertex],
        polygon: &Polygon,
        paint: &Paint<'_>,
        draw: Draw,
        style: Style,
    ) {
        // Those of the polygon's lines that belong to the band.
        let top = polygon.top.max(self.lines.start as i16);
        let bottom = polygon.bottom.min(self.lines.end as i16);
        let first = (0..corners.len()).find(|&i| corners[i].y == polygon.top);
        let first = first.unwrap_or(0);
        if polygon.bottom <= polygon.top {
            return self.fill_line(corners, polygon.top, paint, draw, style);
        }
        let has_borders = style.is_frame || style.smooths || style.marks || style.is_full;
        let is_line = !has_borders && is_line(corners);
        let mut sides = [
            Side::new(corners, first, 1),
            Side::new(corners, first, corners.len() - 1),
        ];
        for line in top..bottom {
            for side in &mut sides {
                side.go_on(line);
            }
            let [a, b] = &sides;
            let (a, b) = if (a.x, a.slope) <= (b.x, b.slope) {
                (a, b)
            } else {
                (b, a)
            };
            let (left, right) = (Crossing::new(a, false), Crossing::new(b, true));
            let ends = [
                a.end(line, left.from, paint.w_shift),
                b.end(line, right.to, paint.w_shift),
            ];
            // At least one pixel, but not beyond the screen.
            let end = |from: i32, to: i32| to.max(from + 1).min(WIDTH as i32);
            let from = left.from;
            let row = Line {
                first: (line as usize - self.lines.start) * WIDTH,
                from,
                to: end(from, right.to),
                ends: &ends,
            };
            if has_borders {
                let is_border = line == polygon.top || line == polygon.bottom - 1;
                self.row_with_borders(&row, left, right, is_border, paint, draw, style);
            } else {
                // Borders that lie above or to the right of a polygon are left to its
                // neighbour. The right one begins where the left one ends.
                // A mere line has no neighbours, and neither has a level side at the bottom.
                let is_whole = is_line
                    || line == polygon.bottom - 1 && has_level_bottom(corners, polygon.bottom);
                let from = match a.lean {
                    Lean::FlatRight if !is_whole => left.to,
                    _ => left.from,
                };
                let to = match b.lean {
                    Lean::Upright | Lean::FlatRight => right.to,
                    Lean::FlatLeft if is_whole => right.to,
                    _ if is_line => right.to,
                    _ => right.from,
                };
                let to = if from == left.from {
                    to.max(left.to)
                } else {
                    to
                };
                self.pieces(&row, from, to, paint, draw);
            }
        }
    }

    /// A polygon seen exactly from its edge.
    fn fill_line(
        &mut self,
        corners: &[&Vertex],
        line: i16,
        paint: &Paint<'_>,
        draw: Draw,
        style: Style,
    ) {
        let ends = corners.iter().copied();
        let (Some(a), Some(b)) = (
            ends.clone().min_by_key(|corner| corner.x),
            ends.max_by_key(|corner| corner.x),
        ) else {
            return;
        };
        let ends = [a, b].map(|corner| End {
            w: corner.w >> paint.w_shift,
            z: corner.z as i32,
            values: [
                corner.color[0].into(),
                corner.color[1].into(),
                corner.color[2].into(),
                corner.texture[0].into(),
                corner.texture[1].into(),
            ],
        });
        let from = i32::from(a.x).clamp(0, WIDTH as i32);
        let row = Line {
            first: (line as usize - self.lines.start) * WIDTH,
            from,
            to: i32::from(b.x).max(from + 1).min(WIDTH as i32),
            ends: &ends,
        };
        let pixels = row.first + from as usize..row.first + row.to as usize;
        if style.marks {
            self.marks[pixels.clone()]
                .iter_mut()
                .for_each(|mark| *mark &= !FRESH);
        }
        self.piece(&row, row.from, row.to, paint, draw);
        if style.marks {
            for mark in &mut self.marks[pixels] {
                *mark |= if *mark & FRESH != 0 { EDGE } else { 0 };
            }
        }
    }

    /// Draws some pixels of a line. Beyond its ends everything is as at the ends.
    #[inline(always)]
    fn piece(&mut self, line: &Line<'_>, from: i32, to: i32, paint: &Paint<'_>, draw: Draw) {
        if from >= to {
            return;
        }
        let pixels = line.first + from as usize..line.first + to as usize;
        let mut row = Row {
            colors: &mut self.colors[pixels.clone()],
            depths: &mut self.depths[pixels.clone()],
            marks: &mut self.marks[pixels.clone()],
            under: &mut self.under[pixels],
            skipped: 0,
            length: (to - from) as u32,
        };
        let [left, right] = line.ends;
        if to <= line.from {
            draw(paint, row, left, left);
        } else if from >= line.to {
            draw(paint, row, right, right);
        } else {
            row.skipped = (from - line.from) as u32;
            row.length = (line.to - line.from) as u32;
            draw(paint, row, left, right);
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn row_with_borders(
        &mut self,
        line: &Line<'_>,
        left: Crossing,
        right: Crossing,
        is_border: bool,
        paint: &Paint<'_>,
        draw: Draw,
        style: Style,
    ) {
        let (from, to) = (left.from.min(line.from), right.to.max(line.to));
        if !(style.is_frame || style.smooths || style.marks) {
            return self.pieces(line, from, to, paint, draw);
        }
        // Where the right border begins that is not the left one, too.
        let next = right.from.max(left.to).min(right.to.max(left.to));
        // The first and the last line are borders from end to end.
        let borders = if is_border && style.marks {
            [(from, to), (to, to)]
        } else {
            [(left.from, left.to), (next, right.to)]
        };
        for (from, to) in borders {
            self.keep(line.first, from, to, style.smooths);
        }
        if style.is_frame && !is_border {
            for (from, to) in borders {
                self.pieces(line, from, to, paint, draw);
            }
        } else {
            self.pieces(line, from, to, paint, draw);
        }
        for (from, to) in borders {
            self.finish_border(line.first, from, to, [&left, &right], style);
        }
    }

    /// Remembers pixels that a border may cover only in part.
    #[inline(always)]
    fn keep(&mut self, first: usize, from: i32, to: i32, smooths: bool) {
        let pixels = first + from as usize..first + to.max(from) as usize;
        let marks = &mut self.marks[pixels.clone()];
        if smooths {
            let old = self.colors[pixels.clone()].iter().zip(&self.depths[pixels]);
            let kept = &mut self.covered[from as usize & (WIDTH - 1)..];
            for ((mark, (&color, &depth)), kept) in marks.iter_mut().zip(old).zip(kept) {
                *mark &= !FRESH;
                *kept = Pixel {
                    color,
                    depth,
                    mark: *mark & !COVERAGE,
                };
            }
        } else {
            marks.iter_mut().for_each(|mark| *mark &= !FRESH);
        }
    }

    /// Notes at which pixels of a border the polygon was drawn, and how much it covers.
    #[inline(always)]
    fn finish_border(
        &mut self,
        first: usize,
        from: i32,
        to: i32,
        [left, right]: [&Crossing; 2],
        style: Style,
    ) {
        let edge = if style.marks { EDGE } else { 0 };
        // The console counts how much the right side covers from its first pixel on that does
        // not belong to the left one.
        let hidden = (left.to - right.from).max(0);
        for x in from..to {
            let at = first + x as usize;
            let mark = self.marks[at];
            if mark & FRESH == 0 {
                continue;
            }
            if !style.smooths {
                self.marks[at] = mark | edge;
                continue;
            }
            // Where both sides go through a pixel, the left one counts.
            let inside = if x < left.to {
                left.inside(x)
            } else if x >= right.from && right.x[0] != right.x[1] {
                right.inside(x - hidden)
            } else {
                31
            };
            if inside >= 31 && !style.marks {
                continue;
            }
            let old = self.covered[x as usize & (WIDTH - 1)];
            if inside <= 0 && !style.marks {
                (self.colors[at], self.depths[at]) = (old.color, old.depth);
                self.marks[at] = old.mark;
            } else {
                self.under[at] = old;
                let coverage = (inside.clamp(1, 31) as u32) << COVERAGE.trailing_zeros();
                self.marks[at] = mark | coverage | edge;
            }
        }
    }

    /// The same as `piece`, also across the ends.
    #[inline(always)]
    fn pieces(&mut self, line: &Line<'_>, from: i32, to: i32, paint: &Paint<'_>, draw: Draw) {
        if from >= line.from && to <= line.to {
            return self.piece(line, from, to, paint, draw);
        }
        self.piece(line, from, to.min(line.from), paint, draw);
        self.piece(line, from.max(line.from), to.min(line.to), paint, draw);
        self.piece(line, from.max(line.to), to, paint, draw);
    }
}

/// A line of a polygon, with the values at its ends.
struct Line<'a> {
    /// The first pixel of the picture's line.
    first: usize,
    from: i32,
    to: i32,
    ends: &'a [End; 2],
}
