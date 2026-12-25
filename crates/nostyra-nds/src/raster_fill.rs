//! Goes down the sides of a polygon, and draws the lines between them.

use crate::gx_polygon::{Polygon, Vertex};
use crate::raster_span::{Draw, End, Paint, Pixel, Row, COVERAGE, EDGE, FRESH};
use crate::video::{SCREEN, WIDTH};

/// One side of a polygon, from line to line.
struct Side<'a> {
    corners: &'a [&'a Vertex],
    /// Forwards or backwards through the corners.
    step: usize,
    from: usize,
    to: usize,
    /// With 16 fraction bits.
    x: i32,
    slope: i32,
    left: usize,
}

impl<'a> Side<'a> {
    fn new(corners: &'a [&'a Vertex], top: usize, step: usize) -> Self {
        let mut side = Self {
            corners,
            step,
            from: top,
            to: top,
            x: 0,
            slope: 0,
            left: corners.len(),
        };
        side.go_on(corners[top].y);
        side
    }

    /// Finds the edge that crosses a line.
    fn go_on(&mut self, line: i16) {
        while self.corners[self.to].y <= line && self.left > 0 {
            self.left -= 1;
            self.from = self.to;
            self.to = (self.to + self.step) % self.corners.len();
            let (a, b) = (self.corners[self.from], self.corners[self.to]);
            let height = i32::from(b.y - a.y);
            self.x = i32::from(a.x) << 16;
            self.slope = if height > 0 {
                (i32::from(b.x - a.x) << 16) / height
            } else {
                0
            };
        }
    }

    fn end(&self, line: i16, w_shift: u32) -> End {
        let (a, b) = (self.corners[self.from], self.corners[self.to]);
        let height = i32::from(b.y - a.y).max(1) as u32;
        let at = i32::from(line - a.y).clamp(0, height as i32) as u32;
        let (wa, wb) = (a.w >> w_shift, b.w >> w_shift);
        let (near, far) = (u64::from(at * wa), u64::from((height - at) * wb));
        let factor = if wa == wb {
            ((at << 14) / height) << 2
        } else {
            (((near << 9) / (near + far).max(1)) << 7) as u32
        };
        // 16 fraction bits: 9 are real where it is not linear.
        let mix = |a: i32, b: i32| a + ((i64::from(b - a) * i64::from(factor)) >> 16) as i32;
        let z = i64::from(b.z as i32 - a.z as i32) * i64::from(at) / i64::from(height);
        let color = |i: usize| mix(a.color[i].into(), b.color[i].into());
        let texture = |i: usize| mix(a.texture[i].into(), b.texture[i].into());
        End {
            w: mix(wa as i32, wb as i32).max(0) as u32,
            z: a.z as i32 + z as i32,
            values: [color(0), color(1), color(2), texture(0), texture(1)],
        }
    }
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

pub struct Rows<'a> {
    pub colors: &'a mut [u32],
    pub depths: &'a mut [u32],
    pub marks: &'a mut [u32],
    pub under: &'a mut [Pixel],
    pub covered: &'a mut [Pixel; WIDTH],
}

/// The pixels of a line that a side goes through, and how much of them lies to its left.
#[derive(Clone, Copy)]
struct Crossing {
    from: i32,
    to: i32,
    /// With 16 fraction bits.
    x: [i32; 2],
}

impl Crossing {
    fn new(x: i32, slope: i32, is_right: bool) -> Self {
        let next = x.saturating_add(slope);
        let mut from = x >> 16;
        let mut to = from + 1;
        if is_right && slope == 0 {
            (from, to) = (from - 1, from);
        } else if slope.unsigned_abs() > 1 << 16 {
            from = x.min(next) >> 16;
            to = (x.max(next) >> 16).max(from + 1);
        }
        Self {
            from: from.clamp(0, WIDTH as i32),
            to: to.clamp(0, WIDTH as i32),
            x: [x, next],
        }
    }

    /// From 0 to 32.
    fn left_of(&self, pixel: i32) -> i32 {
        let [low, high] = [self.x[0].min(self.x[1]), self.x[0].max(self.x[1])];
        let width = high - low;
        if width > 1 << 16 {
            let into = (pixel << 16) + 0x8000 - low;
            // The further to the right, the more of the line lies on the other side.
            32 - (into * 32 / width).clamp(0, 32)
        } else {
            ((low + width / 2 - (pixel << 16)) >> 11).clamp(0, 32)
        }
    }
}

impl Rows<'_> {
    pub fn fill(
        &mut self,
        corners: &[&Vertex],
        polygon: &Polygon,
        paint: &Paint<'_>,
        draw: Draw,
        style: Style,
    ) {
        let top = polygon.top.clamp(0, SCREEN as i16);
        // At least one line, even if all corners lie in the same one.
        let bottom = polygon.bottom.max(top + 1).min(SCREEN as i16);
        let first = (0..corners.len()).find(|&i| corners[i].y == polygon.top);
        let first = first.unwrap_or(0);
        if polygon.bottom <= polygon.top {
            return self.fill_line(corners, top, paint, draw, style);
        }
        let has_borders = style.is_frame || style.smooths || style.marks || style.is_full;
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
            let ends = [a, b].map(|side| side.end(line, paint.w_shift));
            // At least one pixel.
            let from = (a.x >> 16).clamp(0, WIDTH as i32 - 1);
            let to = (b.x >> 16).clamp(from + 1, WIDTH as i32);
            let mut row = Line {
                first: line as usize * WIDTH,
                from,
                to,
                ends: &ends,
            };
            if has_borders {
                let left = Crossing::new(a.x, a.slope, false);
                let right = Crossing::new(b.x, b.slope, true);
                // Steep borders belong to the line, flat ones reach beyond it.
                if b.slope != 0 {
                    row.to = ((b.x >> 16) + 1).clamp(row.to, WIDTH as i32);
                }
                let is_border = line == polygon.top || line == polygon.bottom - 1;
                self.row_with_borders(&row, left, right, is_border, paint, draw, style);
            } else {
                self.piece(&row, row.from, row.to, paint, draw);
            }
            for side in &mut sides {
                side.x += side.slope;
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
        if line >= SCREEN as i16 {
            return;
        }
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
        let from = i32::from(a.x).clamp(0, WIDTH as i32 - 1);
        let row = Line {
            first: line as usize * WIDTH,
            from,
            to: i32::from(b.x).clamp(from + 1, WIDTH as i32),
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
            let mut inside = 32;
            if x < left.to {
                inside -= left.left_of(x);
            }
            if x >= right.from && right.x[0] != right.x[1] {
                inside -= 32 - right.left_of(x);
            }
            if inside >= 32 && !style.marks {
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
