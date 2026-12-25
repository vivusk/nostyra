//! From vertices to the lists of polygons that the renderer gets.

use nostyra_core_kit::state_codec::{StateCodec, StateItem};
use nostyra_core_kit::state_fields;

use crate::gx_clip::{clip, outside, ClipVertex, Shape, MOST};
use crate::gx_matrix::Matrix;
use crate::memory::zeroed;

pub const VERTICES: usize = 6144;
pub const POLYGONS: usize = 2048;

/// Bits of POLYGON_ATTR.
const SHOWS_BACK: u32 = 1 << 6;
const SHOWS_FRONT: u32 = 1 << 7;
const SHOWS_AT_FAR_PLANE: u32 = 1 << 12;
const SHOWS_FAR_DOTS: u32 = 1 << 13;

/// A corner on the screen.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Vertex {
    pub x: i16,
    pub y: i16,
    /// 24 bits.
    pub z: u32,
    pub w: u32,
    pub color: [u16; 3],
    pub texture: [i16; 2],
}

state_fields!(Vertex: x, y, z, w, color, texture);

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Polygon {
    pub corners: [u16; MOST],
    pub count: u8,
    pub is_front: bool,
    pub attributes: u32,
    pub texture: u32,
    pub palette: u32,
    /// First line, and the one behind the last.
    pub top: i16,
    pub bottom: i16,
}

state_fields!(Polygon: corners, count, is_front, attributes, texture, palette, top, bottom);

impl Polygon {
    /// Belongs to those that are drawn last.
    pub fn is_translucent(&self) -> bool {
        let alpha = self.attributes >> 16 & 31;
        let format = self.texture >> 26 & 7;
        !matches!(alpha, 0 | 31) || matches!(format, 1 | 6)
    }
}

pub struct List {
    pub vertices: Box<[Vertex; VERTICES]>,
    pub polygons: Box<[Polygon; POLYGONS]>,
    pub vertex_count: u32,
    pub polygon_count: u32,
}

impl List {
    fn new() -> Self {
        Self {
            vertices: zeroed(),
            polygons: zeroed(),
            vertex_count: 0,
            polygon_count: 0,
        }
    }

    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices[..(self.vertex_count as usize).clamp(1, VERTICES)]
    }

    pub fn polygons(&self) -> &[Polygon] {
        &self.polygons[..(self.polygon_count as usize).min(POLYGONS)]
    }
}

impl StateItem for List {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("vertices", &mut *self.vertices);
        codec.field("polygons", &mut *self.polygons);
        codec.field("vertex count", &mut self.vertex_count);
        codec.field("polygon count", &mut self.polygon_count);
    }
}

/// One list is being filled while the other one is drawn.
pub struct Lists {
    pub(crate) lists: [List; 2],
    /// The one that is being filled.
    filling: u8,
    /// Too many polygons or vertices.
    pub overflow: bool,
    /// SWAP_BUFFERS of the list that is drawn: bit 0 no sorting, bit 1 depth by W.
    pub flags: u32,
    /// Counts the lists, for whoever wants to know whether there is a new one.
    pub serial: u32,
}

state_fields!(Lists: lists, filling, overflow, flags, serial);

impl Lists {
    pub fn new() -> Self {
        Self {
            lists: [List::new(), List::new()],
            filling: 0,
            overflow: false,
            flags: 0,
            serial: 0,
        }
    }

    pub fn drawn(&self) -> &List {
        &self.lists[usize::from(self.filling & 1 ^ 1)]
    }

    fn filled(&mut self) -> &mut List {
        &mut self.lists[usize::from(self.filling & 1)]
    }

    pub fn swap(&mut self, flags: u32) {
        self.filling ^= 1;
        self.flags = flags;
        self.serial = self.serial.wrapping_add(1);
        let list = self.filled();
        (list.vertex_count, list.polygon_count) = (0, 0);
    }

    /// RAM_COUNT.
    pub fn counts(&self) -> u32 {
        let list = &self.lists[usize::from(self.filling & 1)];
        list.polygon_count | list.vertex_count << 16
    }

    /// Brings values of a damaged state back into reach.
    pub fn repair(&mut self) {
        self.filling &= 1;
        for list in &mut self.lists {
            list.vertex_count = list.vertex_count.min(VERTICES as u32);
            list.polygon_count = list.polygon_count.min(POLYGONS as u32);
            for vertex in &mut *list.vertices {
                vertex.x = vertex.x.clamp(0, 256);
                vertex.y = vertex.y.clamp(0, 192);
                vertex.z = vertex.z.min(0xFF_FFFF);
                vertex.w = vertex.w.min(i32::MAX as u32);
                vertex.color = vertex.color.map(|c| c & 0x1FF);
            }
            for polygon in &mut *list.polygons {
                polygon.count = polygon.count.min(MOST as u8);
                for corner in &mut polygon.corners {
                    *corner = (*corner).min(VERTICES as u16 - 1);
                }
            }
        }
    }
}

/// The polygon being put together, and what goes into the next vertex.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Assembly {
    /// The last vertex as the program gave it.
    pub position: [i32; 3],
    /// With 5 bits.
    pub color: [i32; 3],
    /// Texture coordinates as given, and after the texture matrix.
    pub given_texture: [i32; 2],
    moved_texture: [i32; 2],
    /// POLYGON_ATTR, and what it becomes at the next BEGIN_VTXS.
    pub attributes: u32,
    pub next_attributes: u32,
    /// TEXIMAGE_PARAM and PLTT_BASE.
    pub texture: u32,
    pub palette: u32,
    pub viewport: [i32; 4],
    pub dot_depth: u32,
    /// BEGIN_VTXS.
    kind: u8,
    corners: [ClipVertex; 4],
    count: u8,
    /// The next triangle of a strip has its corners the other way round.
    is_odd: bool,
    /// Where the last two corners of the strip lie in the list, if they do.
    shared: [u16; 2],
    shares: bool,
}

state_fields!(Assembly: position, color, given_texture, moved_texture, attributes,
    next_attributes, texture, palette, viewport, dot_depth, kind, corners, count, is_odd, shared,
    shares);

impl Assembly {
    pub fn begin(&mut self, kind: u32) {
        self.kind = kind as u8 & 3;
        self.attributes = self.next_attributes;
        self.count = 0;
        self.is_odd = false;
        self.shares = false;
    }

    /// TEXCOORD.
    pub fn place_texture(&mut self, matrix: &Matrix) {
        let [s, t] = self.given_texture;
        self.moved_texture = if self.texture >> 30 == 1 {
            let m = &matrix.0;
            [0, 1].map(|i| {
                let sum = i64::from(s) * i64::from(m[i])
                    + i64::from(t) * i64::from(m[4 + i])
                    + i64::from(m[8 + i])
                    + i64::from(m[12 + i]);
                i32::from((sum >> 12) as i16)
            })
        } else {
            [s, t]
        };
    }

    /// Texture coordinates from a normal (`mode` 2) or a vertex (3), with 12 fraction bits.
    pub fn move_texture(&mut self, mode: u32, [x, y, z]: [i32; 3], matrix: &Matrix) {
        if self.texture >> 30 != mode {
            return;
        }
        let m = &matrix.0;
        self.moved_texture = [0, 1].map(|i| {
            let sum = i64::from(x) * i64::from(m[i])
                + i64::from(y) * i64::from(m[4 + i])
                + i64::from(z) * i64::from(m[8 + i]);
            i32::from(((sum >> 24) as i32).wrapping_add(self.given_texture[i]) as i16)
        });
    }

    /// The next vertex, already in clip coordinates.
    pub fn add(&mut self, position: [i32; 4], lists: &mut Lists) {
        let vertex = ClipVertex {
            position,
            // Halfway into the step, except for 0.
            color: self.color.map(|c| if c == 0 { 0 } else { (c << 4) + 15 }),
            texture: self.moved_texture,
        };
        let count = usize::from(self.count & 3);
        self.corners[count] = vertex;
        self.count = count as u8 + 1;
        let [a, b, c, d] = self.corners;
        match self.kind {
            0 if self.count == 3 => {
                self.finish(&[a, b, c], None, lists);
                self.count = 0;
            }
            1 if self.count == 4 => {
                self.finish(&[a, b, c, d], None, lists);
                self.count = 0;
            }
            2 if self.count == 3 => {
                // Places of the shared corners, then of the last two.
                if self.is_odd {
                    self.finish(&[b, a, c], Some(([1, 0], [0, 2])), lists);
                } else {
                    self.finish(&[a, b, c], Some(([0, 1], [1, 2])), lists);
                }
                self.is_odd = !self.is_odd;
                self.corners = [b, c, c, d];
                self.count = 2;
            }
            3 if self.count == 4 => {
                self.finish(&[a, b, d, c], Some(([0, 1], [3, 2])), lists);
                self.corners = [c, d, c, d];
                self.count = 2;
            }
            _ => {}
        }
    }

    /// A polygon is complete. For strips, `strip` says which corners it has in common with
    /// the polygon before, and which with the next one.
    fn finish(
        &mut self,
        corners: &[ClipVertex],
        strip: Option<([usize; 2], [usize; 2])>,
        lists: &mut Lists,
    ) {
        let shares = std::mem::take(&mut self.shares);
        let mut all = u32::MAX;
        let mut any = 0;
        for corner in corners {
            let planes = outside(corner.position);
            all &= planes;
            any |= planes;
        }
        if all != 0 || any & 1 << 4 != 0 && self.attributes & SHOWS_AT_FAR_PLANE == 0 {
            return;
        }
        let facing = facing(corners);
        if facing > 0 && self.attributes & SHOWS_FRONT == 0
            || facing < 0 && self.attributes & SHOWS_BACK == 0
        {
            return;
        }
        let mut shape = Shape {
            corners: [ClipVertex::default(); MOST],
            count: corners.len(),
        };
        shape.corners[..corners.len()].copy_from_slice(corners);
        if any != 0 {
            clip(&mut shape, any);
        }
        if shape.count < 3 {
            return;
        }
        let reused = strip.filter(|_| shares && any == 0).map(|(old, _)| old);
        let list = lists.filled();
        let new = shape.count - if reused.is_some() { 2 } else { 0 };
        if list.polygon_count as usize >= POLYGONS || list.vertex_count as usize + new > VERTICES {
            lists.overflow = true;
            return;
        }

        let mut polygon = Polygon {
            count: shape.count as u8,
            is_front: facing >= 0,
            attributes: self.attributes,
            texture: self.texture,
            palette: self.palette,
            top: i16::MAX,
            bottom: i16::MIN,
            ..Polygon::default()
        };
        let mut next = list.vertex_count as usize;
        let mut is_dot = true;
        let mut first = None;
        let mut nearest = u32::MAX;
        for i in 0..shape.count {
            let index = match reused {
                Some(places) if places[0] == i => usize::from(self.shared[0]),
                Some(places) if places[1] == i => usize::from(self.shared[1]),
                _ => {
                    list.vertices[next % VERTICES] = self.project(&shape.corners[i]);
                    next += 1;
                    next - 1
                }
            };
            polygon.corners[i] = index as u16;
            let vertex = &list.vertices[index % VERTICES];
            polygon.top = polygon.top.min(vertex.y);
            polygon.bottom = polygon.bottom.max(vertex.y);
            nearest = nearest.min(vertex.w);
            is_dot &= *first.get_or_insert((vertex.x, vertex.y)) == (vertex.x, vertex.y);
        }
        if is_dot && self.attributes & SHOWS_FAR_DOTS == 0 && nearest > self.dot_depth << 9 {
            return;
        }
        list.vertex_count = next as u32;
        list.polygons[list.polygon_count as usize % POLYGONS] = polygon;
        list.polygon_count += 1;
        if let Some((_, last)) = strip.filter(|_| any == 0) {
            self.shared = last.map(|i| polygon.corners[i]);
            self.shares = true;
        }
    }

    /// From clip coordinates to the screen.
    fn project(&self, vertex: &ClipVertex) -> Vertex {
        let [x, y, z, w] = vertex.position.map(i64::from);
        let [x1, y1, x2, y2] = self.viewport.map(i64::from);
        let (width, height) = ((x2 - x1 + 1) & 0x1FF, (y2 - y1 + 1) & 0xFF);
        let w = w.max(1);
        let across = (x + w) * width / (2 * w) + x1;
        let up = (w - y) * height / (2 * w) + (191 - y2);
        let depth = (((z << 14) / w + 0x3FFF) << 9).clamp(0, 0xFF_FFFF);
        Vertex {
            x: across.clamp(0, 256) as i16,
            y: up.clamp(0, 192) as i16,
            z: depth as u32,
            w: w as u32,
            color: vertex.color.map(|c| c as u16),
            texture: vertex.texture.map(|c| c as i16),
        }
    }

    /// Brings values of a damaged state back into reach.
    pub fn repair(&mut self) {
        self.kind &= 3;
        self.count &= 3;
        for value in &mut self.viewport {
            *value &= 0xFF;
        }
        for color in &mut self.color {
            *color &= 31;
        }
        for corner in &mut self.corners {
            corner.color = corner.color.map(|c| c & 0x1FF);
        }
        for index in &mut self.shared {
            *index = (*index).min(VERTICES as u16 - 1);
        }
    }
}

/// Positive if the corners go round anticlockwise as one looks at them, 0 if the polygon is
/// seen from the side.
fn facing(corners: &[ClipVertex]) -> i64 {
    let position = |i: usize| {
        let [x, y, _, w] = corners[i].position;
        [x, y, w]
    };
    let points = [position(0), position(1), position(2)];
    // So few bits that the products fit.
    let largest = points
        .iter()
        .flatten()
        .fold(0, |most, value| most | value.unsigned_abs());
    let shift = (32 - largest.leading_zeros()).saturating_sub(20);
    let [a, b, c] = points.map(|point| point.map(|value| i64::from(value >> shift)));
    (a[0] * (b[1] * c[2] - c[1] * b[2]) - a[1] * (b[0] * c[2] - c[0] * b[2])
        + a[2] * (b[0] * c[1] - c[0] * b[1]))
        .signum()
}
