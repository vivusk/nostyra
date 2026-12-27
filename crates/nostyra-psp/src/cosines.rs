//! The cosine transform of type 4 that decoders of sound are made of.

use crate::maths::{cosine, sine};

/// Complex numbers in the largest transform.
const MOST: usize = 128;

/// What a transform of one size needs.
pub struct Cosines {
    /// Turns of the numbers before and after the transform, and inside of it.
    turns: Vec<[f32; 2]>,
    steps: Vec<[f32; 2]>,
}

fn times([a, b]: [f32; 2], [c, d]: [f32; 2]) -> [f32; 2] {
    [a * c - b * d, a * d + b * c]
}

impl Cosines {
    /// The size is a power of 2, 256 at most.
    pub fn new(size: usize) -> Self {
        // In quarters of a turn.
        let turn = |angle: f32| [cosine(angle), -sine(angle)];
        let half = size / 2;
        let turns = (0..half).map(|i| turn((8 * i + 1) as f32 / (4 * size) as f32));
        let steps = (0..half / 2).map(|i| turn((4 * i) as f32 / half as f32));
        Self {
            turns: turns.collect(),
            steps: steps.collect(),
        }
    }

    /// With N numbers: `sum(x[k] * cos(pi / N * (n + 0.5) * (k + 0.5)))`, by way of a Fourier
    /// transform of half the size.
    pub fn run(&self, x: &mut [f32]) {
        let half = self.turns.len();
        let last = x.len() - 1;
        let mut z = [[0.0; 2]; MOST];
        let z = &mut z[..half];
        for (i, turn) in self.turns.iter().enumerate() {
            let to = i.reverse_bits() >> (usize::BITS - half.ilog2());
            z[to] = times([x[2 * i], x[last - 2 * i]], *turn);
        }
        let mut size = 1;
        while size < half {
            for part in z.chunks_exact_mut(2 * size) {
                let (even, odd) = part.split_at_mut(size);
                let steps = self.steps.iter().step_by(half / 2 / size);
                for ((even, odd), step) in even.iter_mut().zip(odd).zip(steps) {
                    let [a, b] = *even;
                    let [c, d] = times(*odd, *step);
                    (*even, *odd) = ([a + c, b + d], [a - c, b - d]);
                }
            }
            size *= 2;
        }
        for (i, (z, turn)) in z.iter().zip(&self.turns).enumerate() {
            let [a, b] = times(*z, *turn);
            (x[2 * i], x[last - 2 * i]) = (a, -b);
        }
    }
}

#[cfg(test)]
#[test]
fn the_transform_is_what_its_formula_says() {
    for size in [16, 128, 256] {
        let input: Vec<f32> = (0..size)
            .map(|i| ((i * i * 37 + 11 * i) % 201) as f32 - 100.0)
            .collect();
        let mut output = input.clone();
        Cosines::new(size).run(&mut output);
        for (n, output) in output.into_iter().enumerate() {
            let parts = input.iter().enumerate().map(|(k, &x)| {
                let angle = (n as f64 + 0.5) * (k as f64 + 0.5) / size as f64;
                f64::from(x) * (std::f64::consts::PI * angle).cos()
            });
            assert!((parts.sum::<f64>() - f64::from(output)).abs() < 0.01, "{n}");
        }
    }
}
