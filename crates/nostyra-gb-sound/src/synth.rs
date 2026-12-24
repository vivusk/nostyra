//! Turns level changes at exact clocks into samples without aliasing.
//!
//! A step in the level is added as a short band-limited pulse to a buffer of differences;
//! summing that up gives the wave. The work depends on the number of steps only, not on the
//! clocks in between.
//!
//! Nothing here belongs in a save state: after loading one the levels are simply set again,
//! and the output moves on from where it was.

use std::f64::consts::PI;

use super::Model;

pub const SAMPLE_RATE: u32 = 65_536;
/// Clocks per sample, also the number of positions a pulse can have between two samples.
const CLOCKS: usize = 64;
const TAPS: usize = 8;
/// Pulses add up to `1 << FRACTION`.
const FRACTION: u32 = 15;
/// The pass band ends at this part of the sample rate: about 20 kHz.
const CUTOFF: f64 = 0.31;
/// Slowness of the capacitor that removes the constant part of the output: about 20 Hz.
const CAPACITOR: u32 = 9;
/// Loudness: a full swing of one channel at full volume is 30 * 8 of this.
const SCALE: i32 = 45;
/// The same for the Game Boy Advance, whose mixer has a fixed range: see `set_mixer`.
const ADVANCE_SCALE: i32 = 12;
/// Clocks per frame that are kept at most: a second. Later changes count as made then.
const LONGEST: i64 = 1 << 22;
/// The Game Boy's four channels and the two sample channels of the Game Boy Advance.
const CHANNELS: usize = 6;

type Pulse = [i32; TAPS];

pub struct Synth {
    model: Model,
    scale: i32,
    pub samples: Vec<i16>,
    /// Nothing is added and time stands still.
    pub muted: bool,
    /// Volume of each channel, left and right.
    pub gains: [[i32; 2]; CHANNELS],
    current: [[i32; 2]; CHANNELS],
    pulses: Box<[Pulse; CLOCKS]>,
    differences: Vec<[i32; 2]>,
    /// Clock of the first sample in `differences`, and the time up to which all is final.
    origin: u64,
    end: u64,
    sum: [i32; 2],
    charge: [i32; 2],
}

impl Synth {
    pub fn new(model: Model) -> Self {
        Self {
            model,
            scale: match model {
                Model::GameBoy | Model::Color => SCALE,
                Model::Advance => ADVANCE_SCALE,
            },
            samples: Vec::new(),
            muted: false,
            gains: [[0; 2]; CHANNELS],
            current: [[0; 2]; CHANNELS],
            pulses: pulses(),
            differences: vec![[0; 2]; 2048],
            origin: 0,
            end: 0,
            sum: [0; 2],
            charge: [0; 2],
        }
    }

    /// What comes out for a digital value. The Game Boy has a converter per channel, and 0
    /// is its positive end. The Game Boy Advance adds up the digital values.
    #[inline]
    pub fn level(&self, digital: u8) -> i32 {
        match self.model {
            Model::GameBoy | Model::Color => 15 - 2 * i32::from(digital),
            Model::Advance => 2 * i32::from(digital),
        }
    }

    /// Nobody would hear changes of this channel.
    pub fn is_silent(&self, channel: usize) -> bool {
        self.muted || self.gains[channel] == [0; 2]
    }

    /// Time jumped to `clock`: go on from the end of what was played.
    pub fn resume(&mut self, clock: u64) {
        self.origin = self.origin.wrapping_add(clock.wrapping_sub(self.end));
        self.end = clock;
    }

    #[inline]
    pub fn set(&mut self, channel: usize, clock: u64, level: i32) {
        let new = self.gains[channel].map(|gain| gain * level);
        let old = self.current[channel];
        if new == old || self.muted {
            return;
        }
        self.current[channel] = new;
        let (left, right) = (new[0] - old[0], new[1] - old[1]);
        let at = (clock.wrapping_sub(self.origin) as i64).clamp(0, LONGEST) as usize;
        let sample = at / CLOCKS;
        if self.differences.len() < sample + TAPS {
            self.differences.resize(sample + 2 * TAPS, [0; 2]);
        }
        let pulse = &self.pulses[at % CLOCKS];
        let target = &mut self.differences[sample..sample + TAPS];
        for (target, tap) in target.iter_mut().zip(pulse) {
            target[0] += left * tap;
            target[1] += right * tap;
        }
    }

    pub fn finish(&mut self, clock: u64) {
        if self.muted {
            return;
        }
        let count = clock.wrapping_sub(self.origin) as usize / CLOCKS;
        if self.differences.len() < count + TAPS {
            self.differences.resize(count + TAPS, [0; 2]);
        }
        let start = self.samples.len();
        self.samples.resize(start + 2 * count, 0);
        let (mut sum, mut charge) = (self.sum, self.charge);
        let scale = self.scale;
        let frames = self.samples[start..].as_chunks_mut::<2>().0;
        for (frame, difference) in frames.iter_mut().zip(&self.differences) {
            for side in 0..2 {
                sum[side] += difference[side];
                let output = sum[side] - charge[side];
                charge[side] += output >> CAPACITOR;
                let sample = ((output >> 8) * scale) >> (FRACTION - 8);
                frame[side] = sample.clamp(-0x8000, 0x7FFF) as i16;
            }
        }
        (self.sum, self.charge) = (sum, charge);
        // Pulses at the very end reach into the next frame.
        self.differences.copy_within(count..count + TAPS, 0);
        self.differences[TAPS..count + TAPS].fill([0; 2]);
        self.origin = self.origin.wrapping_add((count * CLOCKS) as u64);
        self.end = clock;
    }
}

/// A windowed sinc for each position between two samples.
fn pulses() -> Box<[Pulse; CLOCKS]> {
    let mut pulses = Box::new([[0; TAPS]; CLOCKS]);
    for (position, pulse) in pulses.iter_mut().enumerate() {
        let center = TAPS as f64 / 2.0 - 1.0 + position as f64 / CLOCKS as f64;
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
