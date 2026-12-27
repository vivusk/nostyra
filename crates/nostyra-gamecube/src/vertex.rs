//! Vertices as the game writes them, to vertices as the GPU reads them.

use crate::scene::VERTEX_HEAD;

/// The descriptors of a draw.
pub struct Layout<'a> {
    pub cp: &'a [u32; 256],
    pub format: usize,
    pub coordinates: usize,
}

/// Reads numbers from the stream or from an array in memory.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> u32 {
        let value = self.data.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        u32::from(value)
    }

    fn u16(&mut self) -> u32 {
        self.u8() << 8 | self.u8()
    }

    fn number(&mut self, kind: u32, scale: f32) -> f32 {
        match kind & 7 {
            0 => self.u8() as f32 * scale,
            1 => f32::from(self.u8() as i8) * scale,
            2 => self.u16() as f32 * scale,
            3 => f32::from(self.u16() as i16) * scale,
            _ => f32::from_bits(self.u16() << 16 | self.u16()),
        }
    }

    fn colour(&mut self, kind: u32) -> [u8; 4] {
        let wide = |value: u32, bits: u32| (value * 255 / ((1 << bits) - 1)) as u8;
        match kind & 7 {
            0 => {
                let v = self.u16();
                [wide(v >> 11, 5), wide(v >> 5 & 63, 6), wide(v & 31, 5), 255]
            }
            1 | 2 => {
                let c = [self.u8() as u8, self.u8() as u8, self.u8() as u8, 255];
                self.at += usize::from(kind & 7 == 2);
                c
            }
            3 => {
                let v = self.u16();
                [
                    wide(v >> 12, 4),
                    wide(v >> 8 & 15, 4),
                    wide(v >> 4 & 15, 4),
                    wide(v & 15, 4),
                ]
            }
            4 => {
                let v = self.u8() << 16 | self.u16();
                [
                    wide(v >> 18, 6),
                    wide(v >> 12 & 63, 6),
                    wide(v >> 6 & 63, 6),
                    wide(v & 63, 6),
                ]
            }
            _ => [
                self.u8() as u8,
                self.u8() as u8,
                self.u8() as u8,
                self.u8() as u8,
            ],
        }
    }
}

/// How one part of a vertex is given.
#[derive(Clone, Copy)]
struct Part {
    how: u32,
    kind: u32,
    count: usize,
    scale: f32,
    array: usize,
}

pub struct Decoder<'a> {
    ram: &'a [u8],
    cp: &'a [u32; 256],
    matrix_flags: u32,
    matrices: [u8; 9],
    position: Part,
    normal: Part,
    separate_normals: bool,
    colours: [Part; 2],
    textures: [Part; 8],
    coordinates: usize,
}

fn scaled(kind: u32, fraction: u32) -> f32 {
    if kind & 7 >= 4 {
        1.0
    } else {
        1.0 / (1u32 << (fraction & 31)) as f32
    }
}

impl<'a> Decoder<'a> {
    pub fn new(layout: &Layout<'a>, ram: &'a [u8]) -> Self {
        let cp = layout.cp;
        let (low, high) = (cp[0x50], cp[0x60]);
        let (a, b, c) = (
            cp[0x70 + layout.format],
            cp[0x80 + layout.format],
            cp[0x90 + layout.format],
        );
        let mut matrices = [0; 9];
        for (i, matrix) in matrices.iter_mut().enumerate() {
            let word = cp[if i < 5 { 0x30 } else { 0x40 }];
            *matrix = (word >> (6 * (i % 5)) & 63) as u8;
        }
        let normal_kind = a >> 10 & 7;
        let normal_scale = match normal_kind {
            1 => 1.0 / 64.0,
            3 => 1.0 / 16384.0,
            _ => 1.0,
        };
        // Count, format and fraction of each coordinate lie in three registers.
        let texture = |i: usize| {
            let (bits, fraction) = match i {
                0 => (a >> 21, a >> 25),
                1 => (b, b >> 4),
                2 => (b >> 9, b >> 13),
                3 => (b >> 18, b >> 22),
                4 => (b >> 27, c),
                5 => (c >> 5, c >> 9),
                6 => (c >> 14, c >> 18),
                _ => (c >> 23, c >> 27),
            };
            let kind = bits >> 1 & 7;
            Part {
                how: high >> (2 * i) & 3,
                kind,
                count: 1 + (bits & 1) as usize,
                scale: scaled(kind, fraction),
                array: 4 + i,
            }
        };
        let colour = |i: usize| Part {
            how: low >> (13 + 2 * i) & 3,
            kind: a >> (14 + 4 * i) & 7,
            count: 1,
            scale: 1.0,
            array: 2 + i,
        };
        Self {
            ram,
            cp,
            matrix_flags: low & 0x1FF,
            matrices,
            position: Part {
                how: low >> 9 & 3,
                kind: a >> 1 & 7,
                count: 2 + (a & 1) as usize,
                scale: scaled(a >> 1, a >> 4),
                array: 0,
            },
            normal: Part {
                how: low >> 11 & 3,
                kind: normal_kind,
                count: if a >> 9 & 1 != 0 { 9 } else { 3 },
                scale: normal_scale,
                array: 1,
            },
            separate_normals: a >> 31 != 0 && a >> 9 & 1 != 0,
            colours: [colour(0), colour(1)],
            textures: std::array::from_fn(texture),
            coordinates: layout.coordinates,
        }
    }

    /// Follows an index, or stays in the stream.
    fn part<T>(
        &self,
        stream: &mut Reader<'_>,
        part: Part,
        read: impl FnOnce(&mut Reader<'_>) -> T,
    ) -> Option<T> {
        let index = match part.how {
            0 => return None,
            1 => return Some(read(stream)),
            2 => stream.u8() as usize,
            _ => stream.u16() as usize,
        };
        let base = (self.cp[0xA0 + part.array] & 0x3FF_FFFF) as usize;
        let stride = (self.cp[0xB0 + part.array] & 0xFF) as usize;
        Some(read(&mut Reader {
            data: self.ram,
            at: base + index * stride,
        }))
    }

    /// Appends `count` vertices of the stream.
    pub fn decode(&self, data: &[u8], count: usize, out: &mut Vec<u8>) {
        let mut stream = Reader { data, at: 0 };
        out.reserve(count * (VERTEX_HEAD + 8 * self.coordinates));
        for _ in 0..count {
            let mut matrices = self.matrices;
            for (i, matrix) in matrices.iter_mut().enumerate() {
                if self.matrix_flags >> i & 1 != 0 {
                    *matrix = stream.u8() as u8 & 63;
                }
            }
            let numbers = |r: &mut Reader<'_>, part: Part| {
                let mut values = [0.0f32; 3];
                for value in values.iter_mut().take(part.count.min(3)) {
                    *value = r.number(part.kind, part.scale);
                }
                // Tangents are only passed over.
                for _ in 3..part.count {
                    r.number(part.kind, part.scale);
                }
                values
            };
            let position = self
                .part(&mut stream, self.position, |r| numbers(r, self.position))
                .unwrap_or_default();
            let normal = self
                .part(&mut stream, self.normal, |r| numbers(r, self.normal))
                .unwrap_or_default();
            if self.separate_normals && self.normal.how >= 2 {
                stream.at += 2 * if self.normal.how == 2 { 1 } else { 2 };
            }
            for value in position.iter().chain(&normal) {
                out.extend_from_slice(&value.to_le_bytes());
            }
            for part in self.colours {
                let colour = self
                    .part(&mut stream, part, |r| r.colour(part.kind))
                    .unwrap_or([255; 4]);
                out.extend_from_slice(&colour);
            }
            out.extend_from_slice(&u32::from(matrices[0]).to_le_bytes());
            out.extend_from_slice(&matrices[1..9]);
            for (i, &part) in self.textures.iter().enumerate() {
                let values = self.part(&mut stream, part, |r| numbers(r, part));
                if i < self.coordinates {
                    let values = values.unwrap_or_default();
                    out.extend_from_slice(&values[0].to_le_bytes());
                    out.extend_from_slice(&values[1].to_le_bytes());
                }
            }
        }
    }
}

/// Triangles of a draw, as numbers of its vertices from `base` on. False for lines and
/// points.
pub fn triangles(kind: u8, count: u32, base: u32, out: &mut Vec<u32>) -> bool {
    match kind {
        0 | 1 => {
            for quad in 0..count / 4 {
                let v = base + quad * 4;
                out.extend_from_slice(&[v, v + 1, v + 2, v, v + 2, v + 3]);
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
        _ => return false,
    }
    true
}
