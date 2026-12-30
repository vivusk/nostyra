//! Corners become shapes.

use super::memory::Pages;
use super::registers::bits;
use super::scene::{Corner, Run, Shape};
use super::Gs;

impl Gs {
    /// A corner arrives; with `draws`, it may complete a shape.
    pub(super) fn corner(&mut self, x: u32, y: u32, z: u32, draws: bool) {
        let reg = &self.reg;
        let kind = reg.prim as u32 & 7;
        let attributes = self.attributes();
        let offset = reg.context[attributes as usize >> 9 & 1].offset;
        let (s, t, q) = if attributes >> 8 & 1 != 0 {
            let (u, v) = (reg.uv & 0x3FFF, reg.uv >> 16 & 0x3FFF);
            (u as f32, v as f32, 1.0)
        } else {
            let number = |bits: u32| f32::from_bits(crate::float::operand(bits));
            (
                number(reg.st as u32),
                number((reg.st >> 32) as u32),
                number((reg.rgbaq >> 32) as u32),
            )
        };
        let corner = Corner {
            x: x as i32 - (offset as i32 & 0xFFFF),
            y: y as i32 - ((offset >> 32) as i32 & 0xFFFF),
            z,
            rgba: reg.rgbaq as u32,
            s,
            t,
            q,
            fog: (reg.fog >> 56) as f32,
        };
        if self.waiting < 3 {
            self.corners[self.waiting] = corner;
            self.waiting += 1;
        }
        let [a, b, c] = self.corners;
        match (kind, self.waiting) {
            (0, _) => {
                self.waiting = 0;
                if draws {
                    self.shape(Shape::Point, &[a, a, a]);
                }
            }
            (1 | 2, 2) => {
                self.corners[0] = b;
                self.waiting = (kind - 1) as usize;
                if draws {
                    self.shape(Shape::Line, &[a, b, b]);
                }
            }
            (6, 2) => {
                self.waiting = 0;
                if draws {
                    self.shape(Shape::Sprite, &[a, b, b]);
                }
            }
            (3..=5, 3) => {
                match kind {
                    3 => self.waiting = 0,
                    4 => {
                        self.corners[0] = b;
                        self.corners[1] = c;
                        self.waiting = 2;
                    }
                    _ => {
                        self.corners[1] = c;
                        self.waiting = 2;
                    }
                }
                if draws {
                    self.shape(Shape::Triangle, &[a, b, c]);
                }
            }
            (7, _) => self.waiting = 0,
            _ => {}
        }
    }

    /// The attributes of shapes that count now, in the bits of PRIM.
    pub(super) fn attributes(&self) -> u32 {
        if self.reg.prmodecont & 1 != 0 {
            self.reg.prim as u32
        } else {
            self.reg.prmode as u32
        }
    }

    fn shape(&mut self, shape: Shape, corners: &[Corner; 3]) {
        if self.look_changed {
            self.prepare();
        }
        if self.low.leaves_out() {
            return;
        }
        let context = self.attributes() as usize >> 9 & 1;
        let scissor = self.reg.context[context].scissor;
        let cut = [
            bits(scissor, 0, 11) as i32,
            bits(scissor, 32, 11) as i32,
            bits(scissor, 16, 11) as i32,
            bits(scissor, 48, 11) as i32,
        ];
        if self.low.is_chosen() {
            self.watch(shape, corners, cut);
        }
        let [a, b, c] = corners;
        let range = |a: i32, b: i32, c: i32, low: i32, high: i32| {
            let (first, last) = (a.min(b).min(c), a.max(b).max(c));
            (
                ((first + 15) >> 4).max(low),
                ((last + 15) >> 4).min(high + 1),
            )
        };
        let ((mut left, mut right), (mut top, mut bottom)) = (
            range(a.x, b.x, c.x, cut[0], cut[2]),
            range(a.y, b.y, c.y, cut[1], cut[3]),
        );
        if matches!(shape, Shape::Line | Shape::Point) {
            // A line has no width; its ends are rounded.
            left = (left - 1).max(cut[0]);
            top = (top - 1).max(cut[1]);
            right = (right + 1).min(cut[2] + 1);
            bottom = (bottom + 1).min(cut[3] + 1);
        }
        if left >= right || top >= bottom {
            return;
        }
        let mut pixels = (right - left) as u64 * (bottom - top) as u64;
        if shape == Shape::Triangle {
            let area = i64::from(b.x - a.x) * i64::from(c.y - a.y)
                - i64::from(c.x - a.x) * i64::from(b.y - a.y);
            if area == 0 {
                return;
            }
            pixels = pixels.min(area.unsigned_abs() >> 9);
        }
        self.counts.pixels += pixels;
        self.cover([left, top, right, bottom]);
        match shape {
            Shape::Triangle => self.counts.triangles += 1,
            Shape::Sprite => self.counts.sprites += 1,
            _ => self.counts.others += 1,
        }
        let first = self.scene.corners.len() as u32;
        self.scene.corners.extend_from_slice(corners);
        let look = self.scene.looks.len() as u32 - 1;
        let Some(pass) = &mut self.open else {
            return;
        };
        match pass.runs.last_mut() {
            Some(run)
                if (run.shape, run.look, run.scissor) == (shape, look, cut)
                    && run.first + run.count * 3 == first =>
            {
                run.count += 1;
            }
            _ => pass.runs.push(Run {
                shape,
                look,
                first,
                count: 1,
                scissor: cut,
            }),
        }
    }

    /// Notes that a rectangle will be drawn to. If something in the pass read from there,
    /// a new pass begins.
    fn cover(&mut self, area: [i32; 4]) {
        let begun = self.open.as_ref().is_some_and(|pass| !pass.runs.is_empty());
        let old = self.touched.area;
        let inside = |old: [i32; 4]| {
            old[0] <= area[0] && old[1] <= area[1] && old[2] >= area[2] && old[3] >= area[3]
        };
        if inside(old) && !(begun && self.touched.feedback) {
            return;
        }
        let joined = if old == [0; 4] {
            area
        } else {
            [
                old[0].min(area[0]),
                old[1].min(area[1]),
                old[2].max(area[2]),
                old[3].max(area[3]),
            ]
        };
        let written = self.pages_of(joined);
        let feedback = written.meets(&self.touched.read);
        if feedback && begun {
            self.close();
            self.prepare();
            let written = self.pages_of(area);
            self.touched.area = area;
            self.touched.written = written;
            self.touched.feedback = written.meets(&self.touched.read);
            return;
        }
        self.touched.area = joined;
        self.touched.written.join(&written);
        self.touched.feedback = feedback;
    }

    pub(super) fn pages_of(&self, area: [i32; 4]) -> Pages {
        let Some(pass) = &self.open else {
            return Pages::default();
        };
        let (target, area) = (&pass.target, area.map(|x| x.max(0) as u32));
        let mut pages = Pages::of(target.format, target.frame * 32, target.width, area);
        if target.depth_written {
            pages.join(&Pages::of(
                target.depth_format,
                target.depth * 32,
                target.width,
                area,
            ));
        }
        pages
    }
}
