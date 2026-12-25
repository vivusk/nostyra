//! The rendering engine: from lists of polygons to a picture.

use nostyra_core_kit::state_fields;

use crate::gx_polygon::{List, Lists, Polygon, Vertex};
use crate::memory::Memory;
use crate::raster_fill::{Rows, Style};
use crate::raster_span::{
    Combine, Paint, Pixel, Shadow, Wrap, BY_W, DRAW, FIRST_SHADOW, FOG, FRESH, GENERAL, LAYERED,
    PERSPECTIVE, SHADED, TEXTURED,
};
use crate::textures::{widen, Textures};
use crate::video::{SCREEN, WIDTH};
use crate::vram::{read_banks, Vram};

pub const PIXELS: usize = WIDTH * SCREEN;

/// Bits of DISP3DCNT.
const TEXTURES: u32 = 1;
const HIGHLIGHTS: u32 = 1 << 1;
const TESTS_ALPHA: u32 = 1 << 2;
const BLENDS: u32 = 1 << 3;
pub const SMOOTHS_EDGES: u32 = 1 << 4;
pub const MARKS_EDGES: u32 = 1 << 5;
const HAS_REAR_PICTURE: u32 = 1 << 14;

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

/// 15 bits of depth to 24.
fn deepen(depth: u32) -> u32 {
    let depth = depth & 0x7FFF;
    depth * 0x200 + (depth + 1) / 0x8000 * 0x1FF
}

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

    pub fn at(&self, offset: u32) -> u32 {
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
    pub colors: Vec<u32>,
    pub depths: Vec<u32>,
    pub marks: Vec<u32>,
    /// What lies behind pixels that an edge covers only in part.
    pub under: Vec<Pixel>,
    /// Room for what was at the borders of a line before it was drawn.
    covered: Box<[Pixel; WIDTH]>,
    order: Vec<(u32, u16)>,
    /// The number of the shadow that is being drawn, and whether its far side still is.
    shadow_number: u32,
    is_masking: bool,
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
            under: vec![Pixel::default(); PIXELS],
            covered: Box::new([Pixel::default(); WIDTH]),
            order: Vec::new(),
            shadow_number: 0,
            is_masking: false,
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
        let has_picture = self.registers.control & HAS_REAR_PICTURE != 0;
        if is_same && !has_picture && !self.textures.layout_changed(vram) {
            return;
        }
        self.clear();
        (self.shadow_number, self.is_masking) = (0, false);
        if has_picture {
            self.clear_to_picture(memory, vram);
        }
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
        self.finish();
        let registers = self.registers.clone();
        self.made_from = Some((lists.serial, self.textures.clock, registers));
    }

    fn clear(&mut self) {
        let color = self.registers.at(0x350);
        let alpha = color >> 16 & 31;
        let pixel = widen(color as u16) & 0xFF_FFFF | alpha << 24;
        self.colors.fill(pixel);
        let depth = self.clear_depth();
        self.depths.fill(depth);
        let fog = if color >> 15 & 1 != 0 { FOG } else { 0 };
        self.marks.fill(color >> 24 & 63 | fog);
    }

    /// How far away everything is that no polygon covers.
    pub fn clear_depth(&self) -> u32 {
        deepen(self.registers.at(0x354))
    }

    /// The rear plane from two pictures of 256 by 256 in texture memory: colours, and depths
    /// with a bit for fog.
    fn clear_to_picture(&mut self, memory: &Memory, vram: &Vram) {
        let offset = self.registers.at(0x354) >> 16;
        let [colors, depths] = [2, 3].map(|slot| vram.regions.textures[slot]);
        let number = self.registers.at(0x350) >> 24 & 63;
        for at in 0..PIXELS {
            let x = ((at % WIDTH) as u32 + offset) & 0xFF;
            let y = ((at / WIDTH) as u32 + (offset >> 8)) & 0xFF;
            let address = 2 * (y << 8 | x);
            let color = read_banks(memory, colors, address);
            let depth = u32::from(read_banks(memory, depths, address));
            let alpha = if color >> 15 != 0 { 31 << 24 } else { 0 };
            self.colors[at] = widen(color) & 0xFF_FFFF | alpha;
            self.depths[at] = deepen(depth);
            self.marks[at] = number | if depth >> 15 != 0 { FOG } else { 0 };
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
        let count = usize::from(polygon.count).clamp(1, polygon.corners.len());
        let corners: [&Vertex; 10] = std::array::from_fn(|i| {
            let index = polygon.corners[i % count];
            &list.vertices[usize::from(index) % list.vertices.len()]
        });
        let corners = &corners[..count];

        let control = self.registers.control;
        let mut mode = if by_w { BY_W } else { 0 };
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
            number: number | FRESH | if attributes >> 15 & 1 != 0 { FOG } else { 0 },
            shadow,
            shadow_number: self.shadow_number,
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
        let mut picture = Rows {
            colors: &mut self.colors,
            depths: &mut self.depths,
            marks: &mut self.marks,
            under: &mut self.under,
            covered: &mut self.covered,
        };
        let is_solid = !polygon.is_translucent();
        let style = Style {
            is_frame,
            smooths: is_solid && control & SMOOTHS_EDGES != 0,
            marks: is_solid && control & MARKS_EDGES != 0,
            // Neighbours cover these pixels, too, but nothing may show between them.
            is_full: !is_solid && control & BLENDS != 0,
        };
        picture.fill(corners, polygon, &paint, draw, style);
    }
}
