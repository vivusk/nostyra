//! Lines and points: the console draws them as wide as a register says, graphics chips of
//! today only one dot wide. They become two triangles each, whose corners the vertex
//! shader moves apart.

use crate::scene::VERTEX_HEAD;

/// Bytes that a corner has more than a vertex: the place of the line's other end, then
/// which corner it is, half the width in dots, and one more number: the other end's matrix
/// for a line, for a point how far its texture goes.
pub const CORNER: usize = 28;
pub const LINE: u32 = 1;
pub const POINT: u32 = 2;
/// Where a vertex has its matrix.
const MATRIX: usize = 32;

/// The shape for the shader's key: lines or points in the low bits, and from bit 8 on the
/// coordinates that go on over a point.
pub fn shape(kind: u8, sizes: impl Fn(usize) -> u32) -> u32 {
    match kind {
        5 | 6 => LINE,
        7 => (0..8)
            .filter(|&i| sizes(i) >> 19 & 1 != 0)
            .fold(POINT, |shape, i| shape | 1 << (8 + i)),
        _ => 0,
    }
}

/// Turns the vertices of lines, strips of lines or points into corners. `register` is the
/// one with the widths, in sixths of a dot.
pub fn corners(
    kind: u8,
    register: u32,
    vertices: &[u8],
    coordinates: usize,
    mut base: u32,
    out: &mut Vec<u8>,
    indices: &mut Vec<u32>,
) {
    let length = VERTEX_HEAD + 8 * coordinates;
    let count = vertices.len() / length;
    let vertex = |i: usize| &vertices[i * length..(i + 1) * length];
    let mut shape = |ends: [usize; 2], half: f32, last: [f32; 2]| {
        for (end, number) in ends.into_iter().enumerate() {
            let other = vertex(ends[1 - end]);
            for side in [-1.0f32, 1.0] {
                out.extend_from_slice(vertex(number));
                out.extend_from_slice(&other[..12]);
                let which = if end == 0 { -1.0f32 } else { 1.0 };
                for value in [side, which, half, last[1 - end]] {
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        indices.extend([0, 1, 2, 2, 1, 3].map(|i| base + i));
        base += 4;
    };
    if kind == 7 {
        let half = (register >> 8 & 0xFF) as f32 / 12.0;
        let over = [0.0, 1.0 / 16.0, 0.125, 0.25, 0.5, 1.0, 1.0, 1.0];
        let over = over[(register >> 19 & 7) as usize];
        for i in 0..count {
            shape([i, i], half, [over; 2]);
        }
        return;
    }
    let half = (register & 0xFF) as f32 / 12.0;
    let step = if kind == 5 { 2 } else { 1 };
    for i in (0..count.saturating_sub(1)).step_by(step) {
        let ends = [i, i + 1];
        shape(ends, half, ends.map(|i| f32::from(vertex(i)[MATRIX])));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strip_of_three_is_two_lines() {
        let mut vertices = vec![0; 3 * VERTEX_HEAD];
        for i in 0..3 {
            vertices[i * VERTEX_HEAD + MATRIX] = i as u8 * 3;
        }
        let (mut out, mut indices) = (Vec::new(), Vec::new());
        corners(6, 12, &vertices, 0, 8, &mut out, &mut indices);
        assert_eq!(out.len(), 8 * (VERTEX_HEAD + CORNER));
        assert_eq!(indices[6..], [12, 13, 14, 14, 13, 15]);
        // The third corner is at the second end: beside it is the first end's matrix.
        let third = &out[2 * (VERTEX_HEAD + CORNER)..][..VERTEX_HEAD + CORNER];
        assert_eq!(third[MATRIX], 3);
        let numbers: Vec<f32> = third[VERTEX_HEAD + 12..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        assert_eq!(numbers, [-1.0, 1.0, 1.0, 0.0]);
    }
}
