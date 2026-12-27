//! Vertices as the game writes them, to vertices as the GPU reads them.

use crate::scene::VERTEX_HEAD;

/// The longest vertex for the GPU: the head and eight texture coordinates.
const LONGEST: usize = VERTEX_HEAD + 8 * 8;
/// Where the parts lie in it.
const NORMAL: usize = 12;
const COLOURS: usize = 24;
const MATRICES: usize = 32;

/// How the numbers of a part are written.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    U8,
    I8,
    U16,
    I16,
    Float,
    Colour(u8),
}

/// One part of a vertex.
#[derive(Clone, Copy)]
struct Step {
    /// 1: it stands in the stream itself; 2 and 3: an index of one or two bytes does.
    how: u8,
    kind: Kind,
    /// Numbers that are wanted.
    count: u8,
    /// Bytes to pass in the stream.
    bytes: u8,
    /// Which array the index is for.
    array: u8,
    /// Where it goes.
    to: u8,
    scale: f32,
}

/// The registers that say what vertices look like.
type Key = [u32; 5];

/// What to do for each vertex of one format.
#[derive(Default)]
pub struct Decoder {
    key: Option<Key>,
    steps: Vec<Step>,
}

fn component(kind: u32) -> (Kind, usize) {
    match kind & 7 {
        0 => (Kind::U8, 1),
        1 => (Kind::I8, 1),
        2 => (Kind::U16, 2),
        3 => (Kind::I16, 2),
        _ => (Kind::Float, 4),
    }
}

fn scaled(kind: u32, fraction: u32) -> f32 {
    if kind & 7 >= 4 {
        1.0
    } else {
        1.0 / (1u32 << (fraction & 31)) as f32
    }
}

fn steps([low, high, a, b, c]: Key) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut add = |how: u32, kind: u32, counts: [usize; 2], scale: f32, array: u8, to: usize| {
        let (kind, size) = component(kind);
        if how & 3 != 0 {
            steps.push(Step {
                how: (how & 3) as u8,
                kind,
                count: counts[0] as u8,
                bytes: (size * counts[1]) as u8,
                array,
                to: to as u8,
                scale,
            });
        }
    };
    let position = 2 + (a & 1) as usize;
    let scale = scaled(a >> 1, a >> 4);
    add(low >> 9, a >> 1, [position; 2], scale, 0, 0);
    let scale = match a >> 10 & 7 {
        1 => 1.0 / 64.0,
        3 => 1.0 / 16384.0,
        _ => 1.0,
    };
    // Tangents are only passed over, and so are their indices.
    let tangents = a >> 9 & 1 != 0;
    let numbers = if tangents { 9 } else { 3 };
    add(low >> 11, a >> 10, [3, numbers], scale, 1, NORMAL);
    if tangents && a >> 31 != 0 && low >> 11 & 3 >= 2 {
        let size = (low >> 11 & 3) as usize - 1;
        add(1, 0, [0, 2 * size], 1.0, 1, NORMAL);
    }
    // Count, format and fraction of each coordinate lie in three registers.
    for (i, (bits, fraction)) in [
        (a >> 21, a >> 25),
        (b, b >> 4),
        (b >> 9, b >> 13),
        (b >> 18, b >> 22),
        (b >> 27, c),
        (c >> 5, c >> 9),
        (c >> 14, c >> 18),
        (c >> 23, c >> 27),
    ]
    .into_iter()
    .enumerate()
    {
        let (kind, count) = (bits >> 1, 1 + (bits & 1) as usize);
        let to = VERTEX_HEAD + 8 * i;
        let scale = scaled(kind, fraction);
        add(high >> (2 * i), kind, [count; 2], scale, 4 + i as u8, to);
    }
    // Colours stand between the normal and the coordinates.
    let before = steps.iter().filter(|step| step.array < 2).count();
    for i in (0..2).rev() {
        let how = (low >> (13 + 2 * i) & 3) as u8;
        let kind = (a >> (14 + 4 * i) & 7) as u8;
        if how != 0 {
            let step = Step {
                how,
                kind: Kind::Colour(kind),
                count: 1,
                bytes: [2, 3, 4, 2, 3, 4, 4, 4][usize::from(kind)],
                array: 2 + i as u8,
                to: (COLOURS + 4 * i) as u8,
                scale: 1.0,
            };
            steps.insert(before, step);
        }
    }
    steps
}

fn colour(kind: u8, data: &[u8]) -> [u8; 4] {
    let wide = |value: u32, bits: u32| (value * 255 / ((1 << bits) - 1)) as u8;
    let byte = |i: usize| data.get(i).copied().unwrap_or(0);
    let word = |bytes: usize| (0..bytes).fold(0, |v, i| v << 8 | u32::from(byte(i)));
    match kind {
        0 => {
            let v = word(2);
            [wide(v >> 11, 5), wide(v >> 5 & 63, 6), wide(v & 31, 5), 255]
        }
        1 | 2 => [byte(0), byte(1), byte(2), 255],
        3 => [12, 8, 4, 0].map(|shift| wide(word(2) >> shift & 15, 4)),
        4 => [18, 12, 6, 0].map(|shift| wide(word(3) >> shift & 63, 6)),
        _ => [byte(0), byte(1), byte(2), byte(3)],
    }
}

impl Step {
    /// Reads the part at the start of `data` into its place of a vertex.
    fn read(&self, data: &[u8], vertex: &mut [u8; LONGEST]) {
        fn each<const N: usize>(data: &[u8], to: &mut [u8], number: impl Fn([u8; N]) -> f32) {
            let to = to.as_chunks_mut::<4>().0;
            for (to, from) in to.iter_mut().zip(data.as_chunks::<N>().0) {
                *to = number(*from).to_le_bytes();
            }
        }
        let (to, scale) = (usize::from(self.to), self.scale);
        let Some(to) = vertex.get_mut(to..to + 4 * usize::from(self.count)) else {
            return;
        };
        match self.kind {
            Kind::Float => each(data, to, f32::from_be_bytes),
            Kind::I16 => each(data, to, |b| f32::from(i16::from_be_bytes(b)) * scale),
            Kind::U16 => each(data, to, |b| f32::from(u16::from_be_bytes(b)) * scale),
            Kind::I8 => each(data, to, |[b]| f32::from(b as i8) * scale),
            Kind::U8 => each(data, to, |[b]| f32::from(b) * scale),
            Kind::Colour(kind) => to.copy_from_slice(&colour(kind, data)),
        }
    }
}

impl Decoder {
    /// Gets ready for vertices of a format.
    pub fn prepare(&mut self, cp: &[u32; 256], format: usize) {
        let key = [
            cp[0x50],
            cp[0x60],
            cp[0x70 + format],
            cp[0x80 + format],
            cp[0x90 + format],
        ];
        if self.key != Some(key) {
            self.key = Some(key);
            self.steps = steps(key);
        }
    }

    /// Appends `count` vertices of the stream, with so many texture coordinates.
    pub fn decode(
        &self,
        cp: &[u32; 256],
        ram: &[u8],
        mut data: &[u8],
        count: usize,
        coordinates: usize,
        out: &mut Vec<u8>,
    ) {
        let length = VERTEX_HEAD + 8 * coordinates;
        let flags = self.key.map_or(0, |key| key[0] & 0x1FF);
        let mut vertex = [0; LONGEST];
        vertex[COLOURS..MATRICES].fill(255);
        // The first matrix is a word of its own, the others are bytes.
        let matrix = |i: usize| MATRICES + if i == 0 { 0 } else { 3 + i };
        for i in 0..9 {
            let word = cp[if i < 5 { 0x30 } else { 0x40 }];
            vertex[matrix(i)] = (word >> (6 * (i % 5)) & 63) as u8;
        }
        let arrays: [(usize, usize); 12] = std::array::from_fn(|i| {
            let (base, stride) = (cp[0xA0 + i] & 0x3FF_FFFF, cp[0xB0 + i] & 0xFF);
            (base as usize, stride as usize)
        });
        out.reserve(count * length);
        for _ in 0..count {
            for i in (0..9).filter(|i| flags != 0 && flags >> i & 1 != 0) {
                if let Some((&number, rest)) = data.split_first() {
                    vertex[matrix(i)] = number & 63;
                    data = rest;
                }
            }
            for step in &self.steps {
                let passed = match step.how {
                    1 => usize::from(step.bytes),
                    how => usize::from(how) - 1,
                };
                let (own, rest) = data.split_at(passed.min(data.len()));
                data = rest;
                if step.how == 1 {
                    step.read(own, &mut vertex);
                } else {
                    let index = own.iter().fold(0, |v, &b| v << 8 | usize::from(b));
                    let (base, stride) = arrays[usize::from(step.array)];
                    let at = base + index * stride;
                    // Outside of memory it stays as the vertex before.
                    if let Some(there) = ram.get(at..at + usize::from(step.bytes)) {
                        step.read(there, &mut vertex);
                    }
                }
            }
            out.extend_from_slice(&vertex[..length]);
        }
    }
}

/// Triangles of a draw, as numbers of its vertices from `base` on.
pub fn triangles(kind: u8, count: u32, base: u32, out: &mut Vec<u32>) {
    match kind {
        0 | 1 => {
            for quad in 0..count / 4 {
                let v = base + quad * 4;
                out.extend_from_slice(&[v, v + 1, v + 2, v, v + 2, v + 3]);
            }
            // Three corners that are left over are a triangle. Wind Waker draws the sun's
            // rays so.
            if count % 4 == 3 {
                out.extend(base + count - 3..base + count);
            }
        }
        2 => out.extend(base..base + count / 3 * 3),
        3 => {
            for i in 0..count.saturating_sub(2) {
                let v = base + i;
                // Every other triangle of a strip turns the other way.
                let (second, third) = if i % 2 == 0 { (1, 2) } else { (2, 1) };
                out.extend_from_slice(&[v, v + second, v + third]);
            }
        }
        4 => {
            for i in 1..count.saturating_sub(1) {
                out.extend_from_slice(&[base, base + i, base + i + 1]);
            }
        }
        _ => {}
    }
}
