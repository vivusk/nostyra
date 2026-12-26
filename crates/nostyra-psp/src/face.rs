//! Triangles and rectangles on the screen, ready to be drawn.

/// A value that changes evenly over the screen: at the centre of the first dot, and what one
/// dot to the right or down adds.
#[derive(Clone, Copy, Default, Debug)]
pub struct Plane {
    pub at: f32,
    pub right: f32,
    pub down: f32,
}

/// What a face has at each dot.
pub mod plane {
    pub const DEPTH: usize = 0;
    pub const U: usize = 1;
    pub const V: usize = 2;
    /// One divided by the distance. The places in the texture are multiplied with it.
    pub const NEAR: usize = 3;
    pub const RED: usize = 4;
    pub const FOG: usize = 8;
    pub const SHINE: usize = 9;
    pub const COUNT: usize = 12;
}

/// A corner on the screen, in steps of 1/16 dot.
#[derive(Clone, Copy, Default, Debug)]
pub struct Corner {
    pub x: i32,
    pub y: i32,
    pub depth: f32,
    /// In texels.
    pub texture: [f32; 2],
    pub near: f32,
    pub color: u32,
    pub shine: u32,
    pub fog: f32,
}

/// One side: the column where it crosses the middle of the first row that it touches, in steps
/// of 1/2^20 dot, and how much that changes with every row.
#[derive(Clone, Copy, Default, Debug)]
struct Side {
    from: i32,
    at: i64,
    step: i64,
}

impl Side {
    /// `a` is above of `b`. Triangles with the same two corners get exactly the same side, so
    /// there is no gap between them, and no dot is drawn twice.
    fn new(a: [i32; 2], b: [i32; 2]) -> Self {
        let from = (a[1] + 7) >> 4;
        let high = i64::from(b[1] - a[1]);
        if high <= 0 {
            return Self::default();
        }
        let step = (i64::from(b[0] - a[0]) << 20) / high;
        let below = i64::from(from * 16 + 8 - a[1]);
        Self {
            from,
            at: (i64::from(a[0]) << 16) + ((step * below) >> 4),
            step,
        }
    }

    /// The first dot whose centre is not to the left of it.
    #[inline(always)]
    fn column(&self, row: i32) -> i32 {
        let at = self.at + self.step * i64::from(row - self.from);
        ((at + (8 << 16) - 1) >> 20) as i32
    }
}

#[derive(Clone, Debug)]
pub struct Face {
    /// Number of its drawing.
    pub style: u32,
    /// Rows from, and to but without the last.
    pub rows: [i32; 2],
    /// Where the side with two parts has its corner.
    middle: i32,
    long: Side,
    short: [Side; 2],
    /// Whether the long side is on the left.
    long_is_left: bool,
    /// The dot that the planes begin at.
    pub origin: [i32; 2],
    pub planes: [Plane; plane::COUNT],
    /// Whether colours, fog and distance are the same everywhere.
    pub is_plain: bool,
    pub is_even: bool,
    pub color: u32,
    pub level: u8,
    pub is_soft: bool,
}

/// What a drawing needs of its faces.
#[derive(Clone, Copy)]
pub struct Needs {
    pub style: u32,
    pub clip: [i32; 4],
    pub texture: bool,
    pub is_smooth: bool,
    pub fog: bool,
    pub shine: bool,
}

const ORIGIN: i32 = 1 << 4;

impl Face {
    /// Twice the area, with a sign for the direction of the corners.
    pub fn area(corners: &[Corner; 3]) -> i64 {
        let [a, b, c] = corners;
        i64::from(b.x - a.x) * i64::from(c.y - a.y) - i64::from(c.x - a.x) * i64::from(b.y - a.y)
    }

    pub fn triangle(corners: &[Corner; 3], area: i64, needs: &Needs) -> Option<Self> {
        let mut order = [0, 1, 2];
        order.sort_by_key(|&i| corners[i].y);
        let [top, middle, low] = order.map(|i| [corners[i].x, corners[i].y]);
        let rows = [
            ((top[1] + 7) >> 4).max(needs.clip[1]),
            ((low[1] + 7) >> 4).min(needs.clip[3]),
        ];
        let left = corners[0].x.min(corners[1].x).min(corners[2].x);
        let right = corners[0].x.max(corners[1].x).max(corners[2].x);
        if area == 0
            || rows[0] >= rows[1]
            || (right + 7) >> 4 <= needs.clip[0]
            || (left + 7) >> 4 >= needs.clip[2]
        {
            return None;
        }
        // On which side of the long side the middle corner is.
        let side = i64::from(low[0] - top[0]) * i64::from(middle[1] - top[1])
            - i64::from(middle[0] - top[0]) * i64::from(low[1] - top[1]);
        let mut face = Self {
            style: needs.style,
            rows,
            middle: (middle[1] + 7) >> 4,
            long: Side::new(top, low),
            short: [Side::new(top, middle), Side::new(middle, low)],
            long_is_left: side < 0,
            origin: [corners[0].x / ORIGIN, corners[0].y / ORIGIN],
            planes: [Plane::default(); plane::COUNT],
            is_plain: true,
            is_even: true,
            color: corners[2].color,
            level: 0,
            is_soft: false,
        };
        face.set_planes(corners, area, needs);
        Some(face)
    }

    fn set_planes(&mut self, corners: &[Corner; 3], area: i64, needs: &Needs) {
        let [a, b, c] = corners;
        let near = |value: i32| value as f32 * (1.0 / 16.0);
        let factor = 256.0 / area as f32;
        let (x1, y1) = (near(b.x - a.x) * factor, near(b.y - a.y) * factor);
        let (x2, y2) = (near(c.x - a.x) * factor, near(c.y - a.y) * factor);
        // From the first corner to the centre of the dot where the planes begin.
        let across = near(self.origin[0] * 16 + 8 - a.x);
        let along = near(self.origin[1] * 16 + 8 - a.y);
        let plane = |values: [f32; 3]| {
            let (first, second) = (values[1] - values[0], values[2] - values[0]);
            let right = first * y2 - second * y1;
            let down = second * x1 - first * x2;
            Plane {
                at: values[0] + right * across + down * along,
                right,
                down,
            }
        };
        self.planes[plane::DEPTH] = plane([a.depth, b.depth, c.depth]);
        if needs.texture {
            self.is_even = a.near == b.near && b.near == c.near;
            if self.is_even {
                self.planes[plane::U] = plane(corners.map(|corner| corner.texture[0]));
                self.planes[plane::V] = plane(corners.map(|corner| corner.texture[1]));
            } else {
                self.planes[plane::U] = plane(corners.map(|c| c.texture[0] * c.near));
                self.planes[plane::V] = plane(corners.map(|c| c.texture[1] * c.near));
                self.planes[plane::NEAR] = plane(corners.map(|c| c.near));
            }
        }
        let mut channels = |first: usize, colors: [u32; 3], count: usize| {
            for i in 0..count {
                self.planes[first + i] = plane(colors.map(|c| (c >> (8 * i) & 0xFF) as f32));
            }
        };
        if needs.is_smooth && !(a.color == b.color && b.color == c.color) {
            channels(plane::RED, [a.color, b.color, c.color], 4);
            self.is_plain = false;
        }
        if needs.shine {
            let shine = if needs.is_smooth {
                [a.shine, b.shine, c.shine]
            } else {
                [c.shine; 3]
            };
            channels(plane::SHINE, shine, 3);
        }
        if needs.fog {
            self.planes[plane::FOG] = plane([a.fog, b.fog, c.fog]);
        }
    }

    /// A rectangle. Its colour and distance are those of the second corner.
    pub fn sprite(a: &Corner, b: &Corner, needs: &Needs) -> Option<Self> {
        let rows = [
            ((a.y.min(b.y) + 7) >> 4).max(needs.clip[1]),
            ((a.y.max(b.y) + 7) >> 4).min(needs.clip[3]),
        ];
        let (left, right) = (a.x.min(b.x), a.x.max(b.x));
        if rows[0] >= rows[1]
            || left == right
            || (right + 7) >> 4 <= needs.clip[0]
            || (left + 7) >> 4 >= needs.clip[2]
        {
            return None;
        }
        let side = |x: i32| Side {
            from: 0,
            at: i64::from(x) << 16,
            step: 0,
        };
        let mut planes = [Plane::default(); plane::COUNT];
        planes[plane::DEPTH].at = b.depth;
        planes[plane::FOG].at = b.fog;
        for i in 0..3 {
            planes[plane::SHINE + i].at = (b.shine >> (8 * i) & 0xFF) as f32;
        }
        let origin = [a.x / ORIGIN, a.y / ORIGIN];
        if needs.texture {
            let (wide, high) = ((b.x - a.x) as f32 / 16.0, (b.y - a.y) as f32 / 16.0);
            let across = (origin[0] * 16 + 8 - a.x) as f32 / 16.0;
            let along = (origin[1] * 16 + 8 - a.y) as f32 / 16.0;
            // Corners at the lower left and the upper right mean that the texture lies on its
            // side.
            let is_turned = (b.x > a.x) != (b.y > a.y);
            for (i, at) in [plane::U, plane::V].into_iter().enumerate() {
                let way = b.texture[i] - a.texture[i];
                let plane = &mut planes[at];
                if (i == 0) != is_turned {
                    plane.right = way / wide;
                    plane.at = a.texture[i] + plane.right * across;
                } else {
                    plane.down = way / high;
                    plane.at = a.texture[i] + plane.down * along;
                }
            }
        }
        Some(Self {
            style: needs.style,
            rows,
            middle: rows[1],
            long: side(left),
            short: [side(right); 2],
            long_is_left: true,
            origin,
            planes,
            is_plain: true,
            is_even: true,
            color: b.color,
            level: 0,
            is_soft: false,
        })
    }

    /// Texels per dot, squared.
    pub fn density(&self, corners: &[Corner; 3], area: i64) -> f32 {
        let [a, b, c] = corners.map(|corner| corner.texture);
        let texels = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        texels.abs() * 256.0 / area.unsigned_abs() as f32
    }

    /// Its dots in a row: from, and to but without the last.
    #[inline(always)]
    pub fn columns(&self, row: i32, clip: &[i32; 4]) -> [i32; 2] {
        let short = &self.short[usize::from(row >= self.middle)];
        let (long, short) = (self.long.column(row), short.column(row));
        let (from, to) = if self.long_is_left {
            (long, short)
        } else {
            (short, long)
        };
        [from.max(clip[0]), to.min(clip[2])]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn needs() -> Needs {
        Needs {
            style: 0,
            clip: [0, 0, 480, 272],
            texture: false,
            is_smooth: false,
            fog: false,
            shine: false,
        }
    }

    fn corner(x: i32, y: i32) -> Corner {
        Corner {
            x,
            y,
            ..Corner::default()
        }
    }

    #[test]
    fn a_fan_covers_every_dot_once() {
        // Around a point somewhere in a square.
        let around = [[33, 21], [2005, 9], [1999, 1803], [1010, 2222], [17, 1650]];
        for center in [[700, 801], [1333, 1207], [40, 30]] {
            let mut dots = vec![0_u8; 480 * 272];
            for i in 0..around.len() {
                let next = around[(i + 1) % around.len()];
                let corners = [center, around[i], next].map(|[x, y]| corner(x, y));
                let area = Face::area(&corners);
                let Some(face) = Face::triangle(&corners, area, &needs()) else {
                    continue;
                };
                for row in face.rows[0]..face.rows[1] {
                    let [from, to] = face.columns(row, &needs().clip);
                    for column in from..to {
                        dots[(row * 480 + column) as usize] += 1;
                    }
                }
            }
            assert!(dots.iter().all(|&count| count < 2));
            // Everything well inside is there.
            for row in 5..100 {
                for column in 5..120 {
                    assert_eq!(dots[row * 480 + column], 1, "{column} {row}");
                }
            }
        }
    }

    #[test]
    fn a_sprite_covers_what_it_says() {
        let face = Face::sprite(&corner(16, 32), &corner(160, 48), &needs());
        let face = face.expect("it has dots");
        assert_eq!(face.rows, [2, 3]);
        assert_eq!(face.columns(2, &needs().clip), [1, 10]);
    }
}
