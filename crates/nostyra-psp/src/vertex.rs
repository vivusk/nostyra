//! How vertices lie in memory.

use crate::texture::unpack;

/// Bytes and kinds of a vertex, from the register that says so.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    texture: Field,
    color: Field,
    normal: Field,
    position: Field,
    weight: Field,
    pub weights: usize,
    pub morphs: usize,
    /// Of one morph.
    size: usize,
    /// With all of them.
    pub stride: usize,
    pub is_flat: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Field {
    /// 0 if there is none.
    kind: u8,
    at: usize,
}

/// A vertex as it was in memory.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub weights: [f32; 8],
    pub texture: [f32; 2],
    pub color: Option<u32>,
    pub normal: [f32; 3],
    pub position: [f32; 3],
}

const UNIT: [usize; 4] = [0, 1, 2, 4];

impl Layout {
    pub fn new(kind: u32) -> Self {
        let mut at = 0_usize;
        let mut widest = 1;
        let mut field = |kind: u32, unit: usize, count: usize| {
            if kind == 0 || unit == 0 {
                return Field::default();
            }
            at = at.next_multiple_of(unit);
            widest = widest.max(unit);
            let place = at;
            at += unit * count;
            Field {
                kind: kind as u8,
                at: place,
            }
        };
        let of = |shift: u32| kind >> shift & 3;
        let unit = |shift: u32| UNIT[of(shift) as usize];
        let weights = (kind >> 14 & 7) as usize + 1;
        let weight = field(of(9), unit(9), weights);
        let texture = field(of(0), unit(0), 2);
        let color = kind >> 2 & 7;
        let color = field(color, [0, 0, 0, 0, 2, 2, 2, 4][color as usize], 1);
        let normal = field(of(5), unit(5), 3);
        let position = field(of(7), unit(7), 3);
        let size = at.next_multiple_of(widest);
        let morphs = (kind >> 18 & 7) as usize + 1;
        Self {
            texture,
            color,
            normal,
            position,
            weight,
            weights: if weight.kind == 0 { 0 } else { weights },
            morphs,
            size,
            stride: size * morphs,
            is_flat: kind >> 23 & 1 != 0,
        }
    }

    pub fn has_normals(&self) -> bool {
        self.normal.kind != 0
    }

    /// A vertex from its bytes, of which there are enough. `factors` are those of the morphs.
    #[inline(always)]
    pub fn read(&self, bytes: &[u8], factors: &[f32; 8]) -> Vertex {
        if self.morphs == 1 {
            return self.read_one(bytes);
        }
        self.read_morphs(bytes, factors)
    }

    #[inline(never)]
    fn read_morphs(&self, bytes: &[u8], factors: &[f32; 8]) -> Vertex {
        let mut sum = Vertex::default();
        let mut color = [0.0_f32; 4];
        for (part, &factor) in bytes
            .chunks_exact(self.size.max(1))
            .zip(factors)
            .take(self.morphs)
        {
            let one = self.read_one(part);
            sum.weights = one.weights;
            for i in 0..2 {
                sum.texture[i] += one.texture[i] * factor;
            }
            for i in 0..3 {
                sum.normal[i] += one.normal[i] * factor;
                sum.position[i] += one.position[i] * factor;
            }
            let channels = one.color.unwrap_or(0).to_le_bytes();
            for (sum, channel) in color.iter_mut().zip(channels) {
                *sum += f32::from(channel) * factor;
            }
        }
        if self.color.kind != 0 {
            sum.color = Some(u32::from_le_bytes(color.map(|channel| channel as u8)));
        }
        sum
    }

    #[inline(always)]
    fn read_one(&self, bytes: &[u8]) -> Vertex {
        let short = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let word = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let float = |at: usize| f32::from_bits(word(at));
        // Whole numbers mean parts of 128 or 32768, but not on the screen.
        let (by_byte, by_short) = if self.is_flat {
            (1.0, 1.0)
        } else {
            (1.0 / 128.0, 1.0 / 32768.0)
        };
        let unsigned = |field: Field, i: usize| match field.kind {
            1 => f32::from(bytes[field.at + i]) * by_byte,
            2 => f32::from(short(field.at + 2 * i)) * by_short,
            _ => float(field.at + 4 * i),
        };
        let signed = |field: Field, i: usize| match field.kind {
            1 => f32::from(bytes[field.at + i] as i8) * by_byte,
            2 => f32::from(short(field.at + 2 * i) as i16) * by_short,
            _ => float(field.at + 4 * i),
        };
        let mut vertex = Vertex::default();
        for i in 0..self.weights {
            vertex.weights[i] = match self.weight.kind {
                1 => f32::from(bytes[self.weight.at + i]) / 128.0,
                2 => f32::from(short(self.weight.at + 2 * i)) / 32768.0,
                _ => float(self.weight.at + 4 * i),
            };
        }
        if self.texture.kind != 0 {
            vertex.texture = [unsigned(self.texture, 0), unsigned(self.texture, 1)];
        }
        vertex.color = match self.color.kind {
            0..=3 => None,
            7 => Some(word(self.color.at)),
            kind => Some(unpack(short(self.color.at).into(), u32::from(kind) - 4)),
        };
        if self.normal.kind != 0 {
            vertex.normal = [0, 1, 2].map(|i| signed(self.normal, i));
        }
        if self.position.kind != 0 {
            vertex.position = [0, 1, 2].map(|i| signed(self.position, i));
            if self.is_flat && self.position.kind == 2 {
                // Depth has no sign.
                vertex.position[2] = short(self.position.at + 4).into();
            }
        }
        vertex
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_aligned_to_their_size() {
        // Texture of two bytes, colour 8888, position of three shorts.
        let layout = Layout::new(1 | 7 << 2 | 2 << 7);
        assert_eq!(
            (layout.color.at, layout.position.at, layout.stride),
            (4, 8, 16)
        );
        let mut bytes = vec![64, 32, 0, 0, 1, 2, 3, 4];
        bytes.extend([0x00, 0x40, 0x00, 0xC0, 0, 0, 0, 0]);
        let vertex = layout.read(&bytes, &[0.0; 8]);
        assert_eq!(vertex.texture, [0.5, 0.25]);
        assert_eq!(vertex.color, Some(0x0403_0201));
        assert_eq!(vertex.position, [0.5, -0.5, 0.0]);
    }

    #[test]
    fn flat_vertices_count_dots() {
        let layout = Layout::new(2 | 2 << 7 | 1 << 23);
        let bytes: Vec<u8> = [5_u16, 7, 480, 0xFFFF, 0xFFFF]
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        let vertex = layout.read(&bytes, &[0.0; 8]);
        assert_eq!((layout.stride, vertex.texture), (10, [5.0, 7.0]));
        assert_eq!(vertex.position, [480.0, -1.0, 65535.0]);
    }

    #[test]
    fn morphs_are_added_up() {
        let layout = Layout::new(3 << 7 | 1 << 18);
        let bytes: Vec<u8> = [1.0_f32, 2.0, 3.0, 5.0, 6.0, 7.0]
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        let mut factors = [0.0; 8];
        factors[..2].copy_from_slice(&[0.5, 0.25]);
        assert_eq!(layout.read(&bytes, &factors).position, [1.75, 2.5, 3.25]);
    }
}
