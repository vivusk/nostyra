//! From coefficients to differences of samples (8.5).

/// Where the coefficients of a block belong, by their order in the stream.
pub const ZIGZAG: [u8; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];

/// By the remainder of the quantizer: for places in even columns and rows, in odd ones, and
/// for all others.
const SCALES: [[i32; 3]; 6] = [
    [10, 16, 13],
    [11, 18, 14],
    [13, 20, 16],
    [14, 23, 18],
    [16, 25, 20],
    [18, 29, 23],
];

/// Quantizers of the two chroma planes, from 30 on.
const CHROMA: [u8; 22] = [
    29, 30, 31, 32, 32, 33, 34, 34, 35, 35, 36, 36, 37, 37, 37, 38, 38, 38, 39, 39, 39, 39,
];

pub fn chroma_quantizer(quantizer: i32, offset: i32) -> i32 {
    let index = (quantizer + offset).clamp(0, 51);
    if index < 30 {
        index
    } else {
        CHROMA[index as usize - 30].into()
    }
}

/// What a good stream has fits into 16 bits everywhere. The others stay in there, so that no
/// sum overflows.
fn fit(number: i32) -> i32 {
    number.clamp(-0x8000, 0x7FFF)
}

/// The scale of each place of a block.
pub fn scales(quantizer: i32) -> [i32; 16] {
    let scales = SCALES[quantizer as usize % 6];
    std::array::from_fn(|at| {
        let kind = match (at % 2, at / 4 % 2) {
            (0, 0) => 0,
            (1, 1) => 1,
            _ => 2,
        };
        scales[kind] << (quantizer / 6)
    })
}

pub fn scale(level: i32, scale: i32) -> i32 {
    fit(level * scale)
}

fn butterfly([a, b, c, d]: [i32; 4]) -> [i32; 4] {
    let (even, odd) = ([a + c, a - c], [(b >> 1) - d, b + (d >> 1)]);
    [
        even[0] + odd[1],
        even[1] + odd[0],
        even[1] - odd[0],
        even[0] - odd[1],
    ]
}

/// Adds the differences to the samples of a block.
pub fn add(block: &[i32; 16], plane: &mut [u8], stride: usize) {
    let mut rows = [[0; 4]; 4];
    for (row, line) in rows.iter_mut().zip(block.as_chunks().0) {
        *row = butterfly(*line);
    }
    let mut columns = [[0; 4]; 4];
    for (x, column) in columns.iter_mut().enumerate() {
        *column = butterfly([rows[0][x], rows[1][x], rows[2][x], rows[3][x]]);
    }
    for (y, line) in plane.chunks_mut(stride).take(4).enumerate() {
        for (sample, column) in line.iter_mut().zip(&columns) {
            let difference = (column[y] + 32) >> 6;
            *sample = (i32::from(*sample) + difference).clamp(0, 255) as u8;
        }
    }
}

/// Adds the same difference to all samples of a block that has only its first coefficient.
pub fn add_even(first: i32, plane: &mut [u8], stride: usize) {
    let difference = (first + 32) >> 6;
    for line in plane.chunks_mut(stride).take(4) {
        for sample in &mut line[..4] {
            *sample = (i32::from(*sample) + difference).clamp(0, 255) as u8;
        }
    }
}

/// The first coefficients of all blocks of a macroblock, from their own transform.
pub fn first_of_luma(levels: &[i32; 16], quantizer: i32) -> [i32; 16] {
    let sums =
        |[a, b, c, d]: [i32; 4]| [a + b + c + d, a + b - c - d, a - b - c + d, a - b + c - d];
    let level = |at: usize| fit(levels[at]);
    let rows: [[i32; 4]; 4] = std::array::from_fn(|y| sums([0, 1, 2, 3].map(|x| level(4 * y + x))));
    let columns: [[i32; 4]; 4] = std::array::from_fn(|x| sums(rows.map(|row| row[x])));
    let (scale, shift) = (SCALES[quantizer as usize % 6][0], quantizer / 6);
    std::array::from_fn(|at| {
        let sum = columns[at % 4][at / 4] * scale;
        fit(if shift >= 2 {
            sum << (shift - 2)
        } else {
            (sum + (1 << (1 - shift))) >> (2 - shift)
        })
    })
}

pub fn first_of_chroma(levels: [i32; 4], quantizer: i32) -> [i32; 4] {
    let [a, b, c, d] = levels.map(fit);
    let sums = [a + b + c + d, a - b + c - d, a + b - c - d, a - b - c + d];
    let scale = SCALES[quantizer as usize % 6][0] << (quantizer / 6);
    sums.map(|sum| fit((sum * scale) >> 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_blocks_are_a_short_way() {
        for first in [-0x8000, -4000, -33, -32, 0, 31, 32, 500, 0x7FFF] {
            let mut block = [0; 16];
            block[0] = first;
            let (mut one, mut other) = ([100; 16], [100; 16]);
            add(&block, &mut one, 4);
            add_even(first, &mut other, 4);
            assert_eq!(one, other);
        }
    }

    #[test]
    fn nothing_overflows() {
        let worst = |sign: i32| std::array::from_fn(|at| if at % 3 == 0 { sign } else { -sign });
        for sign in [i32::MAX, i32::MIN + 1, 0x7FFF, -0x8000] {
            let levels: [i32; 16] = worst(sign);
            for quantizer in 0..52 {
                let block = first_of_luma(&levels, quantizer);
                add(&block, &mut [128; 16], 4);
                first_of_chroma([levels[0]; 4], quantizer);
            }
        }
        // The largest one that the arithmetic decoder gives.
        assert_eq!(scale(0x2_0000, scales(51)[5]), 0x7FFF);
    }
}
