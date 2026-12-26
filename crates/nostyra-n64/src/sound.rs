//! Brings the samples of a game to the rate of the frontend.

/// Left and right.
pub type Sample = [i16; 2];

/// How many samples of the game make one of the output.
pub const POINTS: usize = 16;
const PLACES: usize = 256;
const BITS: u32 = 14;
/// The factors of one output sample add up to this.
const ONE: i32 = 1 << BITS;
/// Tones from this part of the highest possible one on are left out.
const EDGE: f64 = 0.94;

/// A low-pass filter for 256 places between two samples. It lets the tones of the game
/// through, and not what would be mirrored above them.
pub struct Filter(Box<[[i16; POINTS]; PLACES]>);

/// Only with operations that give the same result everywhere, unlike the one of the host.
fn sine_of_half_turns(x: f64) -> f64 {
    let whole = x.round();
    let y = (x - whole) * std::f64::consts::PI;
    let mut term = y;
    let mut sum = y;
    for n in 1..12 {
        term *= -y * y / f64::from(2 * n * (2 * n + 1));
        sum += term;
    }
    if whole as i64 & 1 == 0 {
        sum
    } else {
        -sum
    }
}

impl Filter {
    pub fn new() -> Self {
        Self(Box::new(std::array::from_fn(|place| {
            let shape: [f64; POINTS] = std::array::from_fn(|n| {
                // The middle lies between the two samples in the middle.
                let x = n as f64 - (POINTS / 2 - 1) as f64 - place as f64 / PLACES as f64;
                let away = x / (POINTS / 2) as f64;
                let window = (1.0 - away * away).max(0.0);
                let wave = x * EDGE;
                let sinc = if wave.abs() < 1e-9 {
                    1.0
                } else {
                    sine_of_half_turns(wave) / (wave * std::f64::consts::PI)
                };
                sinc * window * window
            });
            let sum: f64 = shape.iter().sum();
            let mut factors = shape.map(|value| (value / sum * f64::from(ONE)).round() as i16);
            // Rounding must not change how loud it is.
            let rest = ONE - factors.iter().map(|value| i32::from(*value)).sum::<i32>();
            factors[POINTS / 2 - 1 + place / (PLACES / 2)] += rest as i16;
            factors
        })))
    }

    pub fn apply(&self, input: &[Sample], place: u32) -> Sample {
        let factors = &self.0[place as usize % PLACES];
        let mut sums = [ONE / 2; 2];
        for (sample, factor) in input.iter().zip(factors) {
            for (sum, value) in sums.iter_mut().zip(sample) {
                *sum += i32::from(*value) * i32::from(*factor);
            }
        }
        sums.map(clamp)
    }
}

fn clamp(sum: i32) -> i16 {
    (sum >> BITS).clamp(-0x8000, 0x7FFF) as i16
}

/// Where the sound jumps, because the player went somewhere else in the game, the difference
/// is added and becomes smaller and smaller: that makes no click.
#[derive(Default)]
pub struct Fade {
    /// The last sound that was heard, without what is added.
    last: Sample,
    /// 16 more bits than a sample.
    added: [i32; 2],
}

/// Half of it is gone after four milliseconds.
const FADE_BITS: u32 = 8;

impl Fade {
    pub fn go_on_from(&mut self, now: Sample) {
        for ((added, last), now) in self.added.iter_mut().zip(self.last).zip(now) {
            let jump = i32::from(last) - i32::from(now);
            *added = added.saturating_add(jump.saturating_mul(1 << 16));
        }
    }

    pub fn remember(&mut self, last: Sample) {
        self.last = last;
    }

    pub fn apply(&mut self, sample: Sample) -> Sample {
        std::array::from_fn(|side| {
            let added = &mut self.added[side];
            *added -= *added / (1 << FADE_BITS);
            if added.unsigned_abs() < 1 << 15 {
                *added = 0;
            }
            let sum = i32::from(sample[side]) + (*added >> 16);
            sum.clamp(-0x8000, 0x7FFF) as i16
        })
    }
}
