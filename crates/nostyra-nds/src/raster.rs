//! The rendering engine: from lists of polygons to a picture.

use nostyra_core_kit::state_fields;

use crate::gx_polygon::{List, Lists, Polygon, Vertex};
use crate::memory::Memory;
use crate::raster_span::{
    Combine, Draw, End, Paint, Row, Wrap, BY_W, DRAW, FOG, GENERAL, PERSPECTIVE, SHADED, TEXTURED,
};
use crate::textures::{widen, Textures};
use crate::video::{SCREEN, WIDTH};
use crate::vram::Vram;

const PIXELS: usize = WIDTH * SCREEN;

/// Bits of DISP3DCNT.
const TEXTURES: u32 = 1;
const HIGHLIGHTS: u32 = 1 << 1;
const TESTS_ALPHA: u32 = 1 << 2;
const BLENDS: u32 = 1 << 3;

/// Bits of SWAP_BUFFERS.
const UNSORTED: u32 = 1;
const DEPTH_BY_W: u32 = 2;

#[derive(Clone, PartialEq, Debug)]
pub struct Registers {
    /// DISP3DCNT.
    pub control: u32,
    /// 0x04000330 to 0x040003BF: edge colours, alpha test, clear values, fog and toon.
    table: [u32; 36],
}

state_fields!(Registers: control, table);

impl Registers {
    pub fn write(&mut self, offset: u32, value: u32, mask: u32) {
        let target = match offset {
            0x060 => {
                self.control = self.control & !(mask & 0x4FFF) | value & mask & 0x4FFF;
                return;
            }
            _ => &mut self.table[(offset.wrapping_sub(0x330) >> 2) as usize % 36],
        };
        *target = *target & !mask | value & mask;
    }

    fn at(&self, offset: u32) -> u32 {
        self.table[((offset - 0x330) >> 2) as usize % 36]
    }

    fn toon(&self) -> [u32; 32] {
        std::array::from_fn(|i| {
            let pair = self.at(0x380 + 2 * i as u32);
            widen((pair >> (16 * (i & 1))) as u16)
        })
    }
}

pub struct Raster {
    pub registers: Registers,
    pub textures: Textures,
    colors: Vec<u32>,
    depths: Vec<u32>,
    marks: Vec<u32>,
    order: Vec<(u32, u16)>,
    /// What the picture was made from: list, video memory and registers.
    made_from: Option<(u32, u64, Registers)>,
}

impl Raster {
    pub fn new() -> Self {
        Self {
            registers: Registers {
                control: 0,
                table: [0; 36],
            },
            textures: Textures::new(),
            colors: vec![0; PIXELS],
            depths: vec![0; PIXELS],
            marks: vec![0; PIXELS],
            order: Vec::new(),
            made_from: None,
        }
    }

    /// After loading a state.
    pub fn forget(&mut self) {
        self.textures.clear();
        self.made_from = None;
    }

    /// A line of the picture: 6 bits per colour from bits 0, 8 and 16 on, 5 bits of alpha
    /// from 24.
    pub fn line(&self, line: usize) -> &[u32; WIDTH] {
        const EMPTY: &[u32; WIDTH] = &[0; WIDTH];
        self.colors
            .as_chunks::<WIDTH>()
            .0
            .get(line)
            .unwrap_or(EMPTY)
    }

    pub fn render(&mut self, lists: &Lists, memory: &mut Memory, vram: &Vram) {
        let clock = self.textures.clock;
        let is_same = self
            .made_from
            .as_ref()
            .is_some_and(|(serial, then, registers)| {
                *serial == lists.serial && *then == clock && *registers == self.registers
            });
        if is_same && !self.textures.layout_changed(vram) {
            return;
        }
        self.clear();
        self.textures.begin(vram);
        let list = lists.drawn();
        self.sort(list, lists.flags & UNSORTED == 0);
        let toon = self.registers.toon();
        let order = std::mem::take(&mut self.order);
        for &(_, index) in &order {
            let polygon = &list.polygons()[usize::from(index)];
            self.draw(polygon, list, lists.flags & DEPTH_BY_W != 0, &toon, memory);
        }
        self.order = order;
        let registers = self.registers.clone();
        self.made_from = Some((lists.serial, self.textures.clock, registers));
    }

    fn clear(&mut self) {
        let color = self.registers.at(0x350);
        let alpha = color >> 16 & 31;
        let pixel = widen(color as u16) & 0xFF_FFFF | alpha << 24;
        self.colors.fill(if alpha == 0 { 0 } else { pixel });
        let depth = self.registers.at(0x354) & 0x7FFF;
        self.depths
            .fill(depth * 0x200 + (depth + 1) / 0x8000 * 0x1FF);
        let fog = if color >> 15 & 1 != 0 { FOG } else { 0 };
        self.marks.fill(color >> 24 & 63 | fog);
    }

    /// Opaque polygons first. By their last line, then by their first one; translucent ones
    /// only if the program wants it.
    fn sort(&mut self, list: &List, sorts_all: bool) {
        self.order.clear();
        for (i, polygon) in list.polygons().iter().enumerate() {
            let is_late = polygon.is_translucent();
            let by_line = (polygon.bottom.max(0) as u32) << 8 | polygon.top.max(0) as u32;
            let by_line = if is_late && !sorts_all { 0 } else { by_line };
            self.order
                .push((u32::from(is_late) << 24 | by_line, i as u16));
        }
        self.order.sort_unstable();
    }

    fn draw(
        &mut self,
        polygon: &Polygon,
        list: &List,
        by_w: bool,
        toon: &[u32; 32],
        memory: &mut Memory,
    ) {
        let attributes = polygon.attributes;
        let alpha = attributes >> 16 & 31;
        let kind = attributes >> 4 & 3;
        // Frames and shadows are still to come.
        if alpha == 0 || kind == 3 {
            return;
        }
        let count = usize::from(polygon.count).clamp(1, polygon.corners.len());
        let corners: [&Vertex; 10] = std::array::from_fn(|i| {
            let index = polygon.corners[i % count];
            &list.vertices[usize::from(index) % list.vertices.len()]
        });
        let corners = &corners[..count];

        let control = self.registers.control;
        let mut mode = if by_w { BY_W } else { 0 };
        let format = polygon.texture >> 26 & 7;
        let mut paint = Paint {
            texels: &[],
            width_bits: 0,
            masks: [0; 2],
            wraps: [Wrap::Repeat; 2],
            combine: match kind {
                1 => Combine::Decal,
                2 if control & HIGHLIGHTS != 0 => Combine::Highlight,
                2 => Combine::Toon,
                _ => Combine::Modulate,
            },
            toon,
            alpha,
            least_alpha: if control & TESTS_ALPHA != 0 {
                (self.registers.at(0x340) & 31) + 1
            } else {
                1
            },
            number: attributes >> 24 & 63 | if attributes >> 15 & 1 != 0 { FOG } else { 0 },
            blends: control & BLENDS != 0,
            sets_depth: attributes >> 11 & 1 != 0,
            at_same_depth: attributes >> 14 & 1 != 0,
            w_shift: 0,
        };
        if format != 0 && control & TEXTURES != 0 {
            mode |= TEXTURED;
            let texture = self.textures.find(memory, polygon.texture, polygon.palette);
            let bits = [texture.width_bits, texture.height_bits];
            paint.texels = &self.textures.texels[texture.first..][..1 << (bits[0] + bits[1])];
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
        let mut picture = Rows {
            colors: &mut self.colors,
            depths: &mut self.depths,
            marks: &mut self.marks,
        };
        picture.fill(corners, polygon, &paint, draw);
    }
}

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

struct Rows<'a> {
    colors: &'a mut [u32],
    depths: &'a mut [u32],
    marks: &'a mut [u32],
}

impl Rows<'_> {
    fn fill(&mut self, corners: &[&Vertex], polygon: &Polygon, paint: &Paint<'_>, draw: Draw) {
        let top = polygon.top.clamp(0, SCREEN as i16);
        // At least one line, even if all corners lie in the same one.
        let bottom = polygon.bottom.max(top + 1).min(SCREEN as i16);
        let first = (0..corners.len()).find(|&i| corners[i].y == polygon.top);
        let first = first.unwrap_or(0);
        if polygon.bottom <= polygon.top {
            return self.fill_line(corners, top, paint, draw);
        }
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
            self.row(line, [a.x >> 16, b.x >> 16], &ends, paint, draw);
            for side in &mut sides {
                side.x += side.slope;
            }
        }
    }

    /// A polygon seen exactly from its edge.
    fn fill_line(&mut self, corners: &[&Vertex], line: i16, paint: &Paint<'_>, draw: Draw) {
        let ends = corners.iter().copied();
        let (Some(a), Some(b)) = (
            ends.clone().min_by_key(|corner| corner.x),
            ends.max_by_key(|corner| corner.x),
        ) else {
            return;
        };
        if line < SCREEN as i16 {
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
            self.row(line, [a.x.into(), b.x.into()], &ends, paint, draw);
        }
    }

    #[inline(always)]
    fn row(&mut self, line: i16, x: [i32; 2], ends: &[End; 2], paint: &Paint<'_>, draw: Draw) {
        let from = x[0].clamp(0, WIDTH as i32 - 1) as usize;
        // At least one pixel.
        let to = (x[1].clamp(0, WIDTH as i32) as usize).max(from + 1);
        let first = line as usize * WIDTH;
        let row = Row {
            colors: &mut self.colors[first..first + WIDTH][from..to],
            depths: &mut self.depths[first..first + WIDTH][from..to],
            marks: &mut self.marks[first..first + WIDTH][from..to],
        };
        draw(paint, row, &ends[0], &ends[1]);
    }
}
