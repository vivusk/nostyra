//! Vertices as the game writes them, to vertices as the GPU reads them.

use crate::model::graphics_place;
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

#[inline(always)]
fn colour(kind: u8, data: &[u8]) -> [u8; 4] {
    match (kind, data.first_chunk()) {
        (5.., Some(whole)) => *whole,
        _ => other_colour(kind, data),
    }
}

/// Fewer bytes, or a vertex that is cut off.
fn other_colour(kind: u8, data: &[u8]) -> [u8; 4] {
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

/// The vertices of a draw, for one part after the other.
struct Vertices<'a> {
    /// The stream from this part of the first vertex on.
    data: &'a [u8],
    /// Bytes of a vertex in the stream.
    stride: usize,
    ram: &'a [u8],
    /// Where the part's array is, and from entry to entry.
    array: (usize, usize),
    out: &'a mut [u8],
    /// Bytes of a vertex for the GPU.
    length: usize,
}

impl Step {
    fn run(&self, vertices: Vertices<'_>) {
        match self.how {
            1 => self.numbers::<1>(vertices),
            2 => self.numbers::<2>(vertices),
            _ => self.numbers::<3>(vertices),
        }
    }

    fn numbers<const HOW: u8>(&self, vertices: Vertices<'_>) {
        match self.count {
            2 => self.kinds::<HOW, 2>(vertices),
            3 => self.kinds::<HOW, 3>(vertices),
            _ => self.kinds::<HOW, 1>(vertices),
        }
    }

    #[inline(always)]
    fn kinds<const HOW: u8, const N: usize>(&self, vertices: Vertices<'_>) {
        let scale = self.scale;
        match self.kind {
            Kind::Float => self.each::<HOW, N, 4>(vertices, f32::from_be_bytes),
            Kind::I16 => {
                self.each::<HOW, N, 2>(vertices, |b| f32::from(i16::from_be_bytes(b)) * scale)
            }
            Kind::U16 => {
                self.each::<HOW, N, 2>(vertices, |b| f32::from(u16::from_be_bytes(b)) * scale)
            }
            Kind::I8 => self.each::<HOW, N, 1>(vertices, |[b]| f32::from(b as i8) * scale),
            Kind::U8 => self.each::<HOW, N, 1>(vertices, |[b]| f32::from(b) * scale),
            Kind::Colour(kind) => self.place::<HOW, 1>(vertices, |data| [colour(kind, data)]),
        }
    }

    #[inline(always)]
    fn each<const HOW: u8, const N: usize, const B: usize>(
        &self,
        vertices: Vertices<'_>,
        number: impl Fn([u8; B]) -> f32,
    ) {
        self.place::<HOW, N>(vertices, |data| {
            let (from, _) = data.as_chunks::<B>();
            // There are always so many: `bytes` was made from the count.
            let from = from.first_chunk::<N>().copied().unwrap_or([[0; B]; N]);
            from.map(|bytes| number(bytes).to_le_bytes())
        });
    }

    /// Puts what `read` makes of the part's bytes into each vertex.
    #[inline(always)]
    fn place<const HOW: u8, const N: usize>(
        &self,
        vertices: Vertices<'_>,
        read: impl Fn(&[u8]) -> [[u8; 4]; N],
    ) {
        let Vertices {
            data,
            stride,
            ram,
            array: (base, step),
            out,
            length,
        } = vertices;
        let (to, bytes) = (usize::from(self.to), usize::from(self.bytes));
        // Outside of memory it stays as in the vertex before.
        let mut before = None;
        for (own, vertex) in data.chunks(stride).zip(out.chunks_exact_mut(length)) {
            let there = match HOW {
                1 => own.get(..bytes),
                _ => {
                    let index = match own {
                        [high, low, ..] if HOW == 3 => {
                            usize::from(u16::from_be_bytes([*high, *low]))
                        }
                        [low, ..] => usize::from(*low),
                        [] => 0,
                    };
                    let at = base + index * step;
                    ram.get(at..at + bytes)
                }
            };
            let Some(to) = vertex.get_mut(to..to + 4 * N) else {
                return;
            };
            let new = there.map(&read).or(before);
            if let (Some(to), Some(new)) = (to.as_chunks_mut::<4>().0.first_chunk_mut(), new) {
                *to = new;
                before = Some(new);
            }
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
        data: &[u8],
        count: usize,
        coordinates: usize,
        out: &mut Vec<u8>,
    ) {
        // Everything that the stream does not have.
        let mut vertex = [0; LONGEST];
        vertex[COLOURS..MATRICES].fill(255);
        // The first matrix is a word of its own, the others are bytes.
        let matrix = |i: usize| MATRICES + if i == 0 { 0 } else { 3 + i };
        for i in 0..9 {
            let word = cp[if i < 5 { 0x30 } else { 0x40 }];
            vertex[matrix(i)] = (word >> (6 * (i % 5)) & 63) as u8;
        }
        let start = out.len();
        // Pieces of a fixed size: these are far quicker to copy.
        macro_rules! with {
            ($($n:literal)*) => {
                match coordinates {
                    $($n => repeat::<{ VERTEX_HEAD + 8 * $n }>(&vertex, count, out),)*
                    _ => repeat::<LONGEST>(&vertex, count, out),
                }
            };
        }
        with!(0 1 2 3 4 5 6 7);
        let out = &mut out[start..];
        let length = VERTEX_HEAD + 8 * coordinates;
        let flags = self.key.map_or(0, |key| key[0] & 0x1FF);
        let passed = |step: &Step| match step.how {
            1 => usize::from(step.bytes),
            how => usize::from(how) - 1,
        };
        let stride = flags.count_ones() as usize + self.steps.iter().map(passed).sum::<usize>();
        let mut at = 0;
        for i in (0..9).filter(|i| flags >> i & 1 != 0) {
            let numbers = data.iter().skip(at).step_by(stride);
            for (number, vertex) in numbers.zip(out.chunks_exact_mut(length)) {
                vertex[matrix(i)] = number & 63;
            }
            at += 1;
        }
        for step in &self.steps {
            // Without numbers it is only passed over.
            if step.count == 0 {
                at += passed(step);
                continue;
            }
            let array = usize::from(step.array);
            step.run(Vertices {
                data: data.get(at..).unwrap_or_default(),
                stride,
                ram,
                array: (
                    graphics_place(ram, cp[0xA0 + array]),
                    (cp[0xB0 + array] & 0xFF) as usize,
                ),
                out,
                length,
            });
            at += passed(step);
        }
    }
}

fn repeat<const LENGTH: usize>(vertex: &[u8; LONGEST], count: usize, out: &mut Vec<u8>) {
    if let Some(whole) = vertex.first_chunk::<LENGTH>() {
        out.reserve(count * LENGTH);
        for _ in 0..count {
            out.extend_from_slice(whole);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The vertices that the registers make of a stream, as numbers.
    fn vertices(
        registers: &[(usize, u32)],
        ram: &[u8],
        data: &[u8],
        count: usize,
    ) -> Vec<[f32; 6]> {
        let mut cp = [0; 256];
        for &(register, value) in registers {
            cp[register] = value;
        }
        let (mut decoder, mut out) = (Decoder::default(), Vec::new());
        decoder.prepare(&cp, 0);
        decoder.decode(&cp, ram, data, count, 0, &mut out);
        assert_eq!(out.len(), count * VERTEX_HEAD);
        out.as_chunks::<VERTEX_HEAD>()
            .0
            .iter()
            .map(|vertex| {
                let numbers = vertex.as_chunks::<4>().0;
                std::array::from_fn(|i| f32::from_le_bytes(numbers[i]))
            })
            .collect()
    }

    #[test]
    fn a_place_outside_of_memory_leaves_the_vertex_before() {
        let mut ram = vec![0; 64];
        ram[..6].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        // Three bytes each through an index of one byte.
        let registers = [(0x50, 2 << 9), (0x70, 1), (0xB0, 3)];
        let made = vertices(&registers, &ram, &[0, 1, 200, 0], 4);
        let places: Vec<_> = made.iter().map(|v| [v[0], v[1], v[2]]).collect();
        let (one, two) = ([1.0, 2.0, 3.0], [4.0, 5.0, 6.0]);
        assert_eq!(places, [one, two, two, one]);
    }

    #[test]
    fn the_indices_of_tangents_are_only_passed_over() {
        // A normal in bytes, sixty-fourths, with tangents and an index for each of the three.
        let format = 1 | 1 << 9 | 1 << 10 | 1 << 31;
        let registers = [(0x50, 1 << 9 | 2 << 11), (0x70, format), (0xB1, 9)];
        let mut ram = vec![0; 64];
        ram[..3].copy_from_slice(&[64, 128 + 64, 32]);
        let made = vertices(&registers, &ram, &[7, 8, 9, 0, 5, 6, 1, 2, 3, 0, 5, 6], 2);
        assert_eq!(made[0], [7.0, 8.0, 9.0, 1.0, -1.0, 0.5]);
        assert_eq!(made[1], [1.0, 2.0, 3.0, 1.0, -1.0, 0.5]);
    }
}
