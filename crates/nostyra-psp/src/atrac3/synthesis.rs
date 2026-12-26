//! Samples out of coefficients: a transform for each of four bands, whose pieces overlap, and
//! filters that make one signal of the bands (ATRAC3 in the wiki of MultimediaWiki, "MDCT",
//! "Gain control" and "QMF").

use std::sync::LazyLock;

use nostyra_core_kit::{StateCodec, StateItem};

use super::{Gains, Unit, BANDS, SAMPLES};
use crate::maths::{cosine, exp2, sine};

/// Coefficients of a band, and the samples that a block has of it.
pub const BAND: usize = 256;
/// Complex numbers in the transform.
const HALF: usize = BAND / 2;
/// Half of the filter that joins two bands, with all digits that are published. The other half
/// is its mirror.
#[allow(clippy::excessive_precision)]
const JOIN: [f32; 24] = [
    -0.000_014_619_07,
    -0.000_092_054_79,
    -0.000_056_157_569,
    0.000_301_172_69,
    0.000_242_251_9,
    -0.000_852_938_97,
    -0.000_520_557_4,
    0.002_034_016_9,
    0.000_783_338_91,
    -0.004_215_386_2,
    -0.000_756_149_88,
    0.007_840_294_4,
    -0.000_061_169_922,
    -0.013_441_62,
    0.002_462_682_1,
    0.021_736_089,
    -0.007_801_671,
    -0.034_090_221,
    0.018_809_49,
    0.054_326_009,
    -0.043_596_379,
    -0.099_384_367,
    0.132_079_09,
    0.464_241_59,
];
/// Samples of a band that a filter looks at, and those that are from the last block.
const TAPS: usize = JOIN.len();
const KEPT: usize = TAPS - 1;
/// Samples until a new gain is reached.
const RAMP: usize = 8;
/// More than any sum of coefficients can be.
const MOST: f32 = 1.0e12;

struct Tables {
    /// Turns of the numbers before and after the transform, and inside of it.
    turns: [[f32; 2]; HALF],
    steps: [[f32; 2]; HALF / 2],
    window: [f32; BAND],
    /// For even and for odd samples, the oldest first.
    join: [[f32; TAPS]; 2],
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    // In quarters of a turn.
    let turn = |angle: f32| [cosine(angle), -sine(angle)];
    let rise: [f32; BAND] =
        std::array::from_fn(|i| (sine((i as f32 + 0.5) / 128.0 - 1.0) + 1.0) / 2.0);
    let whole = |i: usize| 2.0 * JOIN[i.min(2 * TAPS - 1 - i)];
    Tables {
        turns: std::array::from_fn(|i| turn((8 * i + 1) as f32 / (4 * BAND) as f32)),
        steps: std::array::from_fn(|i| turn((4 * i) as f32 / HALF as f32)),
        window: std::array::from_fn(|i| {
            let [here, there] = [rise[i], rise[BAND - 1 - i]];
            here / (here * here + there * there)
        }),
        join: [1, 0].map(|odd| std::array::from_fn(|i| whole(2 * i + odd))),
    }
});

fn times([a, b]: [f32; 2], [c, d]: [f32; 2]) -> [f32; 2] {
    [a * c - b * d, a * d + b * c]
}

/// The cosine transform of type 4: `sum(x[k] * cos(pi / 256 * (n + 0.5) * (k + 0.5)))`, by way
/// of a Fourier transform of half its size.
pub fn transform(x: &mut [f32; BAND]) {
    let tables = &*TABLES;
    let mut z = [[0.0; 2]; HALF];
    for (i, turn) in tables.turns.iter().enumerate() {
        let to = i.reverse_bits() >> (usize::BITS - HALF.ilog2());
        z[to] = times([x[2 * i], x[BAND - 1 - 2 * i]], *turn);
    }
    let mut size = 1;
    while size < HALF {
        for part in z.chunks_exact_mut(2 * size) {
            let (even, odd) = part.split_at_mut(size);
            let steps = tables.steps.iter().step_by(HALF / 2 / size);
            for ((even, odd), step) in even.iter_mut().zip(odd).zip(steps) {
                let [a, b] = *even;
                let [c, d] = times(*odd, *step);
                (*even, *odd) = ([a + c, b + d], [a - c, b - d]);
            }
        }
        size *= 2;
    }
    for (i, (z, turn)) in z.iter().zip(&tables.turns).enumerate() {
        let [a, b] = times(*z, *turn);
        (x[2 * i], x[BAND - 1 - 2 * i]) = (a, -b);
    }
}

/// One of the three filters: two bands become one with twice as many samples.
#[derive(Clone, Copy)]
struct Join {
    /// Differences and sums of the last samples.
    kept: [[f32; KEPT]; 2],
}

impl Join {
    fn run(&mut self, low: &[f32], high: &[f32], to: &mut [f32]) {
        let tables = &*TABLES;
        let pairs = || low.iter().zip(high);
        for (odd, kept) in self.kept.iter_mut().enumerate() {
            let mut samples = kept.to_vec();
            if odd == 0 {
                samples.extend(pairs().map(|(low, high)| low - high));
            } else {
                samples.extend(pairs().map(|(low, high)| low + high));
            }
            // The filter is its own mirror: what is newest meets the weights of the other kind.
            let weights = &tables.join[odd];
            for (to, samples) in to[odd..].iter_mut().step_by(2).zip(samples.windows(TAPS)) {
                let parts = samples.iter().zip(weights);
                *to = parts.fold(0.0, |sum, (sample, weight)| sum + sample * weight);
            }
            kept.copy_from_slice(&samples[low.len()..]);
        }
    }
}

/// What a side, or one of two units, has left from its last block.
#[derive(Clone, Copy)]
pub struct Channel {
    /// The second halves of the transforms, which the next ones are added to.
    rest: [[f32; BAND]; BANDS],
    gains: [Gains; BANDS],
    joins: [Join; 3],
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            rest: [[0.0; BAND]; BANDS],
            gains: [Gains::default(); BANDS],
            joins: [Join {
                kept: [[0.0; KEPT]; 2],
            }; 3],
        }
    }
}

fn sync_samples(codec: &mut StateCodec<'_>, samples: &mut [f32]) {
    for sample in samples {
        let mut bits = sample.to_bits();
        codec.item(&mut bits);
        if codec.is_loading() {
            let value = f32::from_bits(bits);
            *sample = if value.abs() <= MOST { value } else { 0.0 };
        }
    }
}

impl StateItem for Channel {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for band in &mut self.rest {
            sync_samples(codec, band);
        }
        codec.field("gains", &mut self.gains);
        for kept in self.joins.iter_mut().flat_map(|join| &mut join.kept) {
            sync_samples(codec, kept);
        }
        if codec.is_loading() {
            self.gains.iter_mut().for_each(Gains::repair);
        }
    }
}

/// A gain, from its power of 2 with 11 more, in parts of [`RAMP`].
fn gain(power: usize) -> f32 {
    exp2(power as f32 / RAMP as f32 - 11.0)
}

const NO_GAIN: usize = 11 * RAMP;

impl Gains {
    fn first(&self) -> f32 {
        let power = usize::from(self.points[0][0]) * RAMP;
        gain(if self.count > 0 { power } else { NO_GAIN })
    }

    fn apply(&self, samples: &mut [f32; BAND]) {
        let points = &self.points[..usize::from(self.count)];
        let mut at = 0;
        for (i, &[power, end]) in points.iter().enumerate() {
            let end = usize::from(end) * RAMP;
            let power = usize::from(power) * RAMP;
            let next = points
                .get(i + 1)
                .map_or(NO_GAIN, |next| usize::from(next[0]) * RAMP);
            let volume = gain(power);
            for sample in samples.iter_mut().take(end).skip(at) {
                *sample *= volume;
            }
            for (j, sample) in samples[end..].iter_mut().take(RAMP).enumerate() {
                *sample *= gain((power * (RAMP - j) + next * j) / RAMP);
            }
            at = end + RAMP;
        }
    }
}

impl Channel {
    /// The samples of the four bands.
    pub fn make_bands(&mut self, unit: &Unit, to: &mut [[f32; BAND]; BANDS]) {
        let window = &TABLES.window;
        let (spectrum, _) = unit.spectrum.as_chunks::<BAND>();
        for (band, (to, spectrum)) in to.iter_mut().zip(spectrum).enumerate() {
            let mut x = *spectrum;
            // Every other band is upside down.
            if band % 2 == 1 {
                x.reverse();
            }
            transform(&mut x);
            let rest = &mut self.rest[band];
            let volume = unit.gains[band].first();
            // The transform has its samples from the middle on, and mirrors of them.
            for i in 0..HALF {
                to[i] = rest[i] - x[HALF + i] * window[i] * volume;
                let (i, from) = (HALF + i, BAND - 1 - i);
                to[i] = rest[i] + x[from] * window[i] * volume;
            }
            for i in 0..HALF {
                rest[i] = x[HALF - 1 - i] * window[BAND - 1 - i];
                rest[HALF + i] = x[i] * window[HALF - 1 - i];
            }
            self.gains[band].apply(to);
            self.gains[band] = unit.gains[band];
        }
    }

    /// One signal out of the four bands.
    pub fn join_bands(&mut self, bands: &[[f32; BAND]; BANDS]) -> [i16; SAMPLES] {
        let [first, second, last] = &mut self.joins;
        let mut halves = [[0.0; 2 * BAND]; 2];
        first.run(&bands[0], &bands[1], &mut halves[0]);
        second.run(&bands[3], &bands[2], &mut halves[1]);
        let mut whole = [0.0; SAMPLES];
        last.run(&halves[0], &halves[1], &mut whole);
        // Beyond what fits it is the last number that does.
        whole.map(|sample| (sample + 0.5).floor() as i16)
    }
}
