//! Turns level changes at arbitrary times into samples without audible aliasing.
//!
//! A change is a step; each step is written as a band-limited one: a windowed sinc whose
//! running sum is the smoothed step. Only the ear notices any of this, so nothing here is
//! part of a save state.

use std::f64::consts::PI;
use std::sync::LazyLock;

/// Samples a step is spread over.
const WIDTH: usize = 16;
/// Positions between two samples that are told apart.
const PHASES: usize = 64;
const UNIT: i32 = 1 << 14;

static KERNEL: LazyLock<Box<[[i32; WIDTH]; PHASES]>> = LazyLock::new(|| {
    let mut table = Box::new([[0; WIDTH]; PHASES]);
    for (phase, row) in table.iter_mut().enumerate() {
        let center = (WIDTH / 2 - 1) as f64 + phase as f64 / PHASES as f64;
        let weights: [f64; WIDTH] = std::array::from_fn(|i| {
            let x = i as f64 - center;
            let window = 0.5 + 0.5 * (PI * x / (WIDTH / 2) as f64).cos();
            let sinc = if x == 0.0 {
                1.0
            } else {
                (PI * 0.9 * x).sin() / (PI * 0.9 * x)
            };
            sinc * if x.abs() < (WIDTH / 2) as f64 {
                window
            } else {
                0.0
            }
        });
        let sum: f64 = weights.iter().sum();
        for (value, weight) in row.iter_mut().zip(weights) {
            *value = (weight / sum * f64::from(UNIT)).round() as i32;
        }
        // Rounding must not leave a level behind.
        row[WIDTH / 2] += UNIT - row.iter().sum::<i32>();
    }
    table
});

#[derive(Clone)]
pub struct StepBuffer {
    /// Samples per clock, as a fraction of 2^32.
    ratio: u64,
    /// Position of clock 0 within the buffer, in samples times 2^32.
    start: u64,
    changes: Vec<[i32; 2]>,
    level: [i32; 2],
}

impl StepBuffer {
    /// `longest` is the most clocks between two calls of [`finish`](Self::finish).
    pub fn new(sample_rate: f64, clock_rate: f64, longest: i32) -> Self {
        let ratio = (sample_rate / clock_rate * 4_294_967_296.0) as u64;
        let samples = ((ratio * longest as u64) >> 32) as usize;
        Self {
            ratio,
            start: 0,
            changes: vec![[0; 2]; samples + WIDTH + 2],
            level: [0; 2],
        }
    }

    /// The level changes by `delta` (left, right) at `clock`.
    #[inline]
    pub fn step(&mut self, clock: i32, delta: [i32; 2]) {
        let position = self.start + self.ratio * clock.max(0) as u64;
        let at = (position >> 32) as usize;
        let phase = (position as u32 >> 26) as usize & (PHASES - 1);
        let Some(target) = self.changes.get_mut(at..at + WIDTH) else {
            return;
        };
        for (cell, weight) in target.iter_mut().zip(&KERNEL[phase]) {
            cell[0] += weight * delta[0];
            cell[1] += weight * delta[1];
        }
    }

    /// Ends a stretch of `clocks` and adds its samples to `out` through `mix`, which gets
    /// the sample's number and its left and right level.
    pub fn finish(&mut self, clocks: i32, mut mix: impl FnMut(usize, [i32; 2])) {
        let end = self.start + self.ratio * clocks.max(0) as u64;
        let count = ((end >> 32) as usize).min(self.changes.len() - WIDTH);
        for (at, change) in self.changes[..count].iter().enumerate() {
            self.level[0] += change[0];
            self.level[1] += change[1];
            mix(at, self.level.map(|level| level / UNIT));
        }
        self.changes.copy_within(count..count + WIDTH, 0);
        let used = count.max(WIDTH);
        self.changes[WIDTH..WIDTH + used].fill([0; 2]);
        self.start = end & 0xFFFF_FFFF;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_settles_at_its_level_and_nothing_gets_lost() {
        let mut steps = StepBuffer::new(1000.0, 10_000.0, 1000);
        let mut out = Vec::new();
        for frame in 0..20 {
            if frame < 10 {
                steps.step(frame * 37 + 3, [100, -50]);
            }
            steps.finish(995, |_, level| out.push(level));
        }
        assert_eq!(out.last(), Some(&[1000, -500]));
        assert!((1989..=1990).contains(&out.len()));
    }
}
