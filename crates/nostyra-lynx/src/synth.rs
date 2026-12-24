//! Turns level changes at exact times into samples without aliasing.
//!
//! A step in the level is added as a short band-limited pulse to a buffer of differences;
//! summing that up gives the wave. The work depends on the number of steps only, not on the
//! time in between.
//!
//! Nothing here belongs in a save state: after loading one the levels are simply set again,
//! and the output moves on from where it was.

use std::f64::consts::PI;

pub const SAMPLE_RATE: u32 = 48_000;
/// 1000 of these units make a sample, 3 a tick of 16 MHz.
const UNITS: i64 = 1000;
const UNITS_PER_TICK: i64 = 3;
/// Positions a pulse can have between two samples.
const POSITIONS: usize = 64;
const TAPS: usize = 8;
/// Pulses add up to `1 << FRACTION`.
const FRACTION: u32 = 12;
/// The pass band ends at this part of the sample rate: about 20 kHz.
const CUTOFF: f64 = 0.42;
/// Slowness of the capacitor that removes the constant part of the output: about 15 Hz.
const CAPACITOR: u32 = 9;

type Pulse = [i32; TAPS];

pub struct Synth {
    pub samples: Vec<i16>,
    /// Nothing is added and time stands still.
    pub muted: bool,
    current: [i32; 2],
    pulses: Box<[Pulse; POSITIONS]>,
    differences: Vec<[i32; 2]>,
    /// In how many frames, this one included, `differences` can hold something.
    active: u8,
    /// Time of the first sample in `differences`, in units, and up to which all is final.
    origin: i64,
    end: i64,
    sum: [i32; 2],
    charge: [i32; 2],
}

impl Synth {
    pub fn new() -> Self {
        Self {
            samples: Vec::new(),
            muted: false,
            current: [0; 2],
            pulses: pulses(),
            differences: vec![[0; 2]; 2048],
            active: 0,
            origin: 0,
            end: 0,
            sum: [0; 2],
            charge: [0; 2],
        }
    }

    /// Time jumped to `clock`: go on from the end of what was played.
    pub fn resume(&mut self, clock: i64) {
        let clock = clock * UNITS_PER_TICK;
        self.origin += clock - self.end;
        self.end = clock;
    }

    /// Changes the output, left and right, by `by`. `clock` does not lie before the end of
    /// the last frame.
    #[inline]
    pub fn step(&mut self, clock: i64, by: [i32; 2]) {
        if self.muted || by == [0; 2] {
            return;
        }
        // Pulses at the very end reach into the next frame.
        self.active = 2;
        self.current[0] += by[0];
        self.current[1] += by[1];
        let at = (clock * UNITS_PER_TICK - self.origin) as u64;
        let sample = (at / UNITS as u64) as usize;
        let position = at % UNITS as u64 * POSITIONS as u64 / UNITS as u64;
        if self.differences.len() < sample + TAPS {
            self.differences.resize(sample + 2 * TAPS, [0; 2]);
        }
        let pulse = &self.pulses[position as usize % POSITIONS];
        let target = &mut self.differences[sample..sample + TAPS];
        for (target, tap) in target.iter_mut().zip(pulse) {
            target[0] += by[0] * tap;
            target[1] += by[1] * tap;
        }
    }

    /// The same with the new output instead of the change.
    pub fn set(&mut self, clock: i64, level: [i32; 2]) {
        let [left, right] = self.current;
        self.step(clock, [level[0] - left, level[1] - right]);
    }

    pub fn finish(&mut self, clock: i64) {
        if self.muted {
            return;
        }
        let clock = clock * UNITS_PER_TICK;
        let count = ((clock - self.origin) / UNITS) as usize;
        if self.differences.len() < count + TAPS {
            self.differences.resize(count + TAPS, [0; 2]);
        }
        let start = self.samples.len();
        self.samples.resize(start + 2 * count, 0);
        self.origin += count as i64 * UNITS;
        self.end = clock;
        let (mut sum, mut charge) = (self.sum, self.charge);
        let is_silent = |side: usize| (sum[side] - charge[side]) >> CAPACITOR == 0;
        if self.active == 0 && is_silent(0) && is_silent(1) {
            return;
        }
        self.active = self.active.saturating_sub(1);
        let frames = self.samples[start..].as_chunks_mut::<2>().0;
        for (frame, difference) in frames.iter_mut().zip(&self.differences) {
            for side in 0..2 {
                sum[side] += difference[side];
                let output = sum[side] - charge[side];
                charge[side] += output >> CAPACITOR;
                frame[side] = (output >> FRACTION).clamp(-0x8000, 0x7FFF) as i16;
            }
        }
        (self.sum, self.charge) = (sum, charge);
        self.differences.copy_within(count..count + TAPS, 0);
        self.differences[TAPS..count + TAPS].fill([0; 2]);
    }
}

/// A windowed sinc for each position between two samples.
fn pulses() -> Box<[Pulse; POSITIONS]> {
    let mut pulses = Box::new([[0; TAPS]; POSITIONS]);
    for (position, pulse) in pulses.iter_mut().enumerate() {
        let center = TAPS as f64 / 2.0 - 1.0 + position as f64 / POSITIONS as f64;
        let taps: [f64; TAPS] = std::array::from_fn(|tap| {
            let x = tap as f64 - center;
            let sinc = if x == 0.0 {
                1.0
            } else {
                (2.0 * PI * CUTOFF * x).sin() / (2.0 * PI * CUTOFF * x)
            };
            let window = 0.5 + 0.5 * (2.0 * PI * x / TAPS as f64).cos();
            sinc * window
        });
        let sum: f64 = taps.iter().sum();
        *pulse = taps.map(|tap| (tap / sum * f64::from(1 << FRACTION)).round() as i32);
        // Exactly one step in total, or the level would drift.
        pulse[TAPS / 2] += (1 << FRACTION) - pulse.iter().sum::<i32>();
    }
    pulses
}
