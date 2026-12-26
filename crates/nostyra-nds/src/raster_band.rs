//! A part of the picture: some lines from side to side. Whoever has one needs nothing else but
//! the [`Scene`] to draw it, so that several can be drawn at the same time.

use std::ops::Range;

use crate::gx_polygon::Vertex;
use crate::raster::{Job, Scene};
use crate::raster_fill::Style;
use crate::raster_span::{
    Combine, Paint, Pixel, Shadow, Wrap, BY_W, DRAW, FIRST_SHADOW, FOG, FRESH, GENERAL, LAYERED,
    PERSPECTIVE, SHADED, TEXTURED,
};
use crate::video::{SCREEN, WIDTH};

/// Bits of DISP3DCNT.
const HIGHLIGHTS: u32 = 1 << 1;
const TESTS_ALPHA: u32 = 1 << 2;
const BLENDS: u32 = 1 << 3;
pub const SMOOTHS_EDGES: u32 = 1 << 4;
pub const MARKS_EDGES: u32 = 1 << 5;

pub struct Band {
    /// The lines it is for.
    pub shown: Range<usize>,
    /// The lines that are drawn: the borders of polygons depend on the lines next to them.
    pub lines: Range<usize>,
    pub colors: Vec<u32>,
    pub depths: Vec<u32>,
    pub marks: Vec<u32>,
    /// What lies behind pixels that an edge covers only in part.
    pub under: Vec<Pixel>,
    /// Room for what was at the borders of a line before it was drawn.
    pub covered: Box<[Pixel; WIDTH]>,
    /// The number of the shadow that is being drawn, and whether its far side still is.
    shadow_number: u32,
    is_masking: bool,
}

impl Band {
    pub fn new(shown: Range<usize>) -> Self {
        let lines = shown.start.saturating_sub(1)..(shown.end + 1).min(SCREEN);
        let size = lines.len() * WIDTH;
        Self {
            shown,
            lines,
            colors: vec![0; size],
            depths: vec![0; size],
            marks: vec![0; size],
            under: vec![Pixel::default(); size],
            covered: Box::new([Pixel::default(); WIDTH]),
            shadow_number: 0,
            is_masking: false,
        }
    }

    /// `None` if the line belongs to another band.
    pub fn line(&self, line: usize) -> Option<&[u32; WIDTH]> {
        let is_shown = self.shown.contains(&line);
        let index = is_shown.then(|| line - self.lines.start)?;
        self.colors.as_chunks().0.get(index)
    }

    /// The rear plane.
    pub fn begin(&mut self, scene: &Scene) {
        // Nothing has this number yet: without a mask there is no shadow.
        (self.shadow_number, self.is_masking) = (FIRST_SHADOW, false);
        if scene.rear.is_empty() {
            let pixel = scene.registers.clear_pixel();
            self.colors.fill(pixel.color);
            self.depths.fill(pixel.depth);
            self.marks.fill(pixel.mark);
            return;
        }
        let depths = self.depths.iter_mut().zip(&mut self.marks);
        let rear = scene.rear.iter().skip(self.lines.start * WIDTH);
        for ((color, (depth, mark)), pixel) in self.colors.iter_mut().zip(depths).zip(rear) {
            (*color, *depth, *mark) = (pixel.color, pixel.depth, pixel.mark);
        }
    }

    /// The whole picture, if all of it is in the scene.
    pub fn draw_all(&mut self, scene: &Scene) {
        self.begin(scene);
        self.draw(scene);
        self.finish(scene);
    }

    pub fn draw(&mut self, scene: &Scene) {
        for job in &scene.jobs {
            self.draw_polygon(scene, job);
        }
    }

    /// Marks of older shadows do not count for the next one.
    fn begin_shadow(&mut self) {
        self.shadow_number = self.shadow_number.wrapping_add(FIRST_SHADOW);
        if self.shadow_number == 0 {
            self.shadow_number = FIRST_SHADOW;
            let under = self.under.iter_mut().map(|pixel| &mut pixel.mark);
            for mark in self.marks.iter_mut().chain(under) {
                *mark &= FIRST_SHADOW - 1;
            }
        }
    }

    fn draw_polygon(&mut self, scene: &Scene, job: &Job) {
        let polygon = &scene.polygons[usize::from(job.polygon)];
        let lines =
            i32::from(polygon.top)..i32::from(polygon.bottom.max(polygon.top.saturating_add(1)));
        let (first, end) = (self.lines.start as i32, self.lines.end as i32);
        let attributes = polygon.attributes;
        // Only the sides are drawn, opaque.
        let is_frame = attributes >> 16 & 31 == 0;
        let alpha = if is_frame { 31 } else { attributes >> 16 & 31 };
        let kind = attributes >> 4 & 3;
        let number = attributes >> 24 & 63;
        let shadow = match (kind, number) {
            (3, 0) => Shadow::Mask,
            (3, _) => Shadow::Cast,
            _ => Shadow::None,
        };
        if shadow == Shadow::Mask && !self.is_masking {
            self.begin_shadow();
        }
        self.is_masking = shadow == Shadow::Mask;
        if lines.end <= first || lines.start >= end {
            return;
        }
        let count = usize::from(polygon.count).clamp(1, polygon.corners.len());
        let corners: [&Vertex; 10] = std::array::from_fn(|i| {
            let index = polygon.corners[i % count];
            &scene.vertices[usize::from(index) % scene.vertices.len()]
        });
        let corners = &corners[..count];

        let control = scene.registers.control;
        let mut mode = if scene.by_w { BY_W } else { 0 };
        if control & SMOOTHS_EDGES != 0 {
            mode |= LAYERED;
        }
        let format = polygon.texture >> 26 & 7;
        let mut paint = Paint {
            texels: &[],
            width_bits: 0,
            masks: [0; 2],
            wraps: [Wrap::Repeat; 2],
            combine: match kind {
                // Without a texture there is only the colour of the corners.
                1 if job.texture.is_some() => Combine::Decal,
                2 if control & HIGHLIGHTS != 0 => Combine::Highlight,
                2 => Combine::Toon,
                _ => Combine::Modulate,
            },
            toon: &scene.toon,
            alpha,
            least_alpha: if control & TESTS_ALPHA != 0 {
                (scene.registers.at(0x340) & 31) + 1
            } else {
                1
            },
            number: number | FRESH | if attributes >> 15 & 1 != 0 { FOG } else { 0 },
            shadow,
            shadow_number: self.shadow_number,
            blends: control & BLENDS != 0,
            sets_depth: attributes >> 11 & 1 != 0,
            at_same_depth: attributes >> 14 & 1 != 0,
            w_shift: 0,
        };
        if let Some(texture) = &job.texture {
            mode |= TEXTURED;
            let bits = [texture.width_bits, texture.height_bits];
            paint.texels = &scene.texels[texture.first..][..1 << (bits[0] + bits[1])];
            paint.width_bits = bits[0];
            paint.masks = bits.map(|bits| (1 << bits) - 1);
            for (axis, bits) in bits.into_iter().enumerate() {
                let repeats = polygon.texture >> (16 + axis) & 1 != 0;
                let mirrors = polygon.texture >> (18 + axis) & 1 != 0;
                let end = 16 << bits;
                let mut inside = corners.iter().map(|corner| i32::from(corner.texture[axis]));
                paint.wraps[axis] = match (repeats, mirrors) {
                    _ if inside.all(|at| (0..end).contains(&at)) => Wrap::Repeat,
                    (true, true) => Wrap::Mirror,
                    (true, false) => Wrap::Repeat,
                    _ => Wrap::Clamp,
                };
            }
        }
        if paint.alpha != 31
            || paint.wraps != [Wrap::Repeat; 2]
            || paint.combine != Combine::Modulate
            || paint.at_same_depth
            || kind == 3
            || paint.least_alpha > 31
            || matches!(format, 1 | 6)
        {
            mode |= GENERAL;
        }
        if corners.iter().any(|corner| corner.color != [511; 3]) {
            mode |= SHADED;
        }
        let most = corners.iter().fold(0, |most, corner| most | corner.w);
        paint.w_shift = (32 - most.leading_zeros()).saturating_sub(16);
        let is_flat = corners.iter().all(|corner| corner.w == corners[0].w);
        if !is_flat {
            mode |= PERSPECTIVE;
        }
        let draw = DRAW[mode as usize % DRAW.len()];
        // Texels may still be translucent, which counts pixel by pixel.
        let is_solid = alpha == 31 && shadow == Shadow::None;
        let style = Style {
            is_frame,
            smooths: is_solid && control & SMOOTHS_EDGES != 0,
            marks: is_solid && control & MARKS_EDGES != 0,
            // Neighbours cover these pixels, too, but nothing may show between them.
            is_full: !is_solid && control & (BLENDS | SMOOTHS_EDGES | MARKS_EDGES) != 0,
        };
        self.fill(corners, polygon, &paint, draw, style);
    }
}
