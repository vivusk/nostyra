//! Triangles, rectangles and lines.

use crate::paint::{Paint, Values, Vram, FRACTION};

/// Where drawing goes.
pub struct Canvas<'a> {
    pub vram: &'a mut Vram,
    pub clut: &'a [u16; 256],
    /// The drawing area: first and last column, first and last line.
    pub columns: [i32; 2],
    pub lines: [i32; 2],
    /// With interlace, lines of the half picture on display stay as they are: those whose
    /// lowest bit is this.
    pub skipped: Option<i32>,
}

/// A corner of a shape.
#[derive(Clone, Copy, Default)]
pub struct Corner {
    pub x: i32,
    pub y: i32,
    pub color: [i32; 3],
    pub place: [i32; 2],
}

impl Corner {
    fn values(&self) -> Values {
        Values {
            color: self.color,
            place: self.place,
        }
    }
}

const HALF: i32 = 1 << (FRACTION - 1);

/// The left or right side of a triangle: for each line the first pixel that is not left of it.
struct Side {
    x: i32,
    /// How far the side is left of `x`, in `1 / height` pixels.
    rest: i32,
    height: i32,
    step: i32,
    step_rest: i32,
}

impl Side {
    /// The side from one corner down to another, at line `y`.
    fn new(from: &Corner, to: &Corner, y: i32) -> Self {
        let height = (to.y - from.y).max(1);
        let width = to.x - from.x;
        let down = width * (y - from.y);
        // Rounded up.
        let whole = -(-down).div_euclid(height);
        Self {
            x: from.x + whole,
            rest: whole * height - down,
            height,
            step: -(-width).div_euclid(height),
            step_rest: (-width).rem_euclid(height),
        }
    }

    fn go_down(&mut self) {
        self.x += self.step;
        self.rest += self.step_rest;
        if self.rest >= self.height {
            self.rest -= self.height;
            self.x -= 1;
        }
    }
}

impl Canvas<'_> {
    fn skips(&self, y: i32) -> bool {
        self.skipped == Some(y & 1)
    }

    /// Draws a triangle and returns how many pixels it has.
    pub fn triangle(&mut self, corners: [Corner; 3], paint: &Paint) -> u32 {
        let [a, b, c] = corners;
        let cross = |p: [i32; 3]| {
            i64::from(p[1] - p[0]) * i64::from(c.y - a.y)
                - i64::from(p[2] - p[0]) * i64::from(b.y - a.y)
        };
        let area = cross([a.x, b.x, c.x]);
        if area == 0 {
            return 0;
        }
        let is_too_big =
            |p: &Corner, q: &Corner| (p.x - q.x).abs() > 1023 || (p.y - q.y).abs() > 511;
        if is_too_big(&a, &b) || is_too_big(&b, &c) || is_too_big(&c, &a) {
            return 0;
        }

        // How much everything changes per column and per line.
        let slope_x = |p: [i32; 3]| ((cross(p) << FRACTION) / area) as i32;
        let slope_y = |p: [i32; 3]| {
            let cross = i64::from(p[2] - p[0]) * i64::from(b.x - a.x)
                - i64::from(p[1] - p[0]) * i64::from(c.x - a.x);
            ((cross << FRACTION) / area) as i32
        };
        let slopes = |slope: &dyn Fn([i32; 3]) -> i32| Values {
            color: std::array::from_fn(|i| slope([a.color[i], b.color[i], c.color[i]])),
            place: std::array::from_fn(|i| slope([a.place[i], b.place[i], c.place[i]])),
        };
        let per_column = slopes(&slope_x);
        let per_line = slopes(&slope_y);
        let base = a
            .values()
            .map(Values::default(), |value, _| (value << FRACTION) + HALF);

        let mut sorted = [&a, &b, &c];
        sorted.sort_by_key(|corner| corner.y);
        let [top, middle, bottom] = sorted;
        // Whether the corner in the middle is on the right.
        let is_right = i64::from(middle.x - top.x) * i64::from(bottom.y - top.y)
            > i64::from(bottom.x - top.x) * i64::from(middle.y - top.y);
        let row = paint.row();
        let mut pixels = 0;
        for (from, to) in [(top, middle), (middle, bottom)] {
            let first = from.y.max(self.lines[0]);
            let end = to.y.min(self.lines[1] + 1);
            if first >= end {
                continue;
            }
            let mut long = Side::new(top, bottom, first);
            let mut short = Side::new(from, to, first);
            for y in first..end {
                let (left, right) = if is_right {
                    (long.x, short.x)
                } else {
                    (short.x, long.x)
                };
                let left = left.max(self.columns[0]);
                let right = right.min(self.columns[1] + 1);
                if left < right && !self.skips(y) {
                    let values = base.after(per_line, y - a.y).after(per_column, left - a.x);
                    let length = right - left;
                    row(
                        self.vram,
                        self.clut,
                        paint,
                        [left, y],
                        length,
                        values,
                        per_column,
                    );
                    pixels += length as u32;
                }
                long.go_down();
                short.go_down();
            }
        }
        pixels
    }

    /// Draws a rectangle and returns how many pixels it has. `flips` turns the texture
    /// around.
    pub fn rectangle(
        &mut self,
        mut corner: Corner,
        size: [i32; 2],
        flips: [bool; 2],
        paint: &Paint,
    ) -> u32 {
        let left = corner.x.max(self.columns[0]);
        let right = (corner.x + size[0]).min(self.columns[1] + 1);
        let first = corner.y.max(self.lines[0]);
        let end = (corner.y + size[1]).min(self.lines[1] + 1);
        if left >= right || first >= end {
            return 0;
        }
        if flips[0] {
            // The hardware takes texels in pairs, and starts with the odd one.
            corner.place[0] |= 1;
        }
        let way = flips.map(|flips| if flips { -1 } else { 1 });
        let base = corner
            .values()
            .map(Values::default(), |value, _| value << FRACTION);
        let per_column = Values {
            place: [way[0] << FRACTION, 0],
            ..Values::default()
        };
        let per_line = Values {
            place: [0, way[1] << FRACTION],
            ..Values::default()
        };
        let row = paint.row();
        let mut pixels = 0;
        for y in first..end {
            if self.skips(y) {
                continue;
            }
            let values = base
                .after(per_line, y - corner.y)
                .after(per_column, left - corner.x);
            row(
                self.vram,
                self.clut,
                paint,
                [left, y],
                right - left,
                values,
                per_column,
            );
            pixels += (right - left) as u32;
        }
        pixels
    }

    /// Draws a line and returns how many pixels it has.
    pub fn line(&mut self, mut from: Corner, mut to: Corner, paint: &Paint) -> u32 {
        let (width, height) = ((to.x - from.x).abs(), (to.y - from.y).abs());
        if width > 1023 || height > 511 {
            return 0;
        }
        let length = width.max(height);
        if from.x > to.x {
            std::mem::swap(&mut from, &mut to);
        }
        let row = paint.row();
        // Positions with 32 fraction bits.
        let slope = |from: i32, to: i32| {
            let way = i64::from(to - from) << 32;
            if length == 0 {
                0
            } else {
                // Away from zero.
                (way + way.signum() * i64::from(length - 1)) / i64::from(length)
            }
        };
        let (step_x, step_y) = (slope(from.x, to.x), slope(from.y, to.y));
        let mut x = (i64::from(from.x) << 32) + (1 << 31) - 1024;
        let mut y = (i64::from(from.y) << 32) + (1 << 31) - if step_y < 0 { 1024 } else { 0 };
        let per_pixel = to.values().map(from.values(), |to, from| {
            ((to - from) << FRACTION) / length.max(1)
        });
        let mut values = from
            .values()
            .map(Values::default(), |value, _| (value << FRACTION) + HALF);
        for _ in 0..=length {
            let at = [(x >> 32) as i32, (y >> 32) as i32];
            if (self.columns[0]..=self.columns[1]).contains(&at[0])
                && (self.lines[0]..=self.lines[1]).contains(&at[1])
                && !self.skips(at[1])
            {
                row(self.vram, self.clut, paint, at, 1, values, per_pixel);
            }
            x += step_x;
            y += step_y;
            values = values.after(per_pixel, 1);
        }
        length as u32 + 1
    }
}
