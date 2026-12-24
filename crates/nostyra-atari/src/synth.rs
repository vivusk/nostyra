//! Turns steps of the sound level into samples without aliasing.
//!
//! The channels make square-edged waves far finer than the output rate. Each edge is added
//! as a short band-limited step at its exact time; adding everything up gives the samples.
//! Whole numbers only, so that the sound is the same on every platform.
//!
//! Nothing here belongs in a save state. Run-ahead and rewinding load one in every frame: the
//! output then goes on from where it was, and hears of the chips' levels again.

use std::f64::consts::PI;
use std::sync::OnceLock;

pub const SAMPLE_RATE: f64 = 48_000.0;

/// Samples that one step is spread over, and places between two samples it can start at.
const TAPS: usize = 16;
const PHASES: usize = 64;
/// The taps of a step add up to 1 << `SCALE`.
const SCALE: u32 = 14;
/// Cutoff relative to half the sample rate.
const CUTOFF: f64 = 0.82;
/// Room for a frame (at most 962 samples on PAL) and for how far the CPU runs past it.
const LENGTH: usize = 2048;
/// The console's output lets no direct current through: about 30 Hz.
const HIGH_PASS: u32 = 8;

type Steps = [[i32; TAPS]; PHASES];

fn steps() -> &'static Steps {
    static STEPS: OnceLock<Box<Steps>> = OnceLock::new();
    STEPS.get_or_init(|| {
        let mut steps = Box::new([[0; TAPS]; PHASES]);
        for (phase, taps) in steps.iter_mut().enumerate() {
            let place =
                |tap: usize| tap as f64 - (TAPS / 2 - 1) as f64 - phase as f64 / PHASES as f64;
            let value = |tap: usize| {
                let x = place(tap);
                let sinc = if x.abs() < 1e-9 {
                    1.0
                } else {
                    (PI * x * CUTOFF).sin() / (PI * x * CUTOFF)
                };
                let window = (PI * x / TAPS as f64).cos().max(0.0).powi(2);
                sinc * window
            };
            let sum: f64 = (0..TAPS).map(value).sum();
            for (tap, out) in taps.iter_mut().enumerate() {
                *out = (value(tap) / sum * f64::from(1 << SCALE)).round() as i32;
            }
            // Exactly: rounding errors would add up to a drift.
            taps[TAPS / 2 - 1] += (1 << SCALE) - taps.iter().sum::<i32>();
        }
        steps
    })
}

/// The chips that make sound.
#[derive(Clone, Copy)]
pub enum Source {
    Tia,
    Pokey,
}

pub struct Synth {
    steps: &'static Steps,
    changes: Box<[i32; LENGTH]>,
    /// Samples per clock and the place of clock 0 in `changes`, both as 32.32.
    rate: u64,
    origin: u64,
    /// What each source is at, up to the last change.
    current: [i32; 2],
    level: i32,
    /// The slow average that the high pass takes away, with `HIGH_PASS` more bits.
    average: i32,
    /// Nothing is added, and time stands still.
    pub muted: bool,
    pub samples: Vec<i16>,
}

impl Synth {
    pub fn new(clock_hz: f64) -> Self {
        Self {
            steps: steps(),
            changes: Box::new([0; LENGTH]),
            rate: (SAMPLE_RATE / clock_hz * (1u64 << 32) as f64) as u64,
            origin: 0,
            current: [0; 2],
            level: 0,
            average: 0,
            muted: false,
            samples: Vec::with_capacity(2 * LENGTH),
        }
    }

    /// A source is at this level from this clock of the frame on.
    #[inline(always)]
    pub fn set(&mut self, source: Source, clock: i32, level: i32) {
        let by = level - self.current[source as usize];
        if self.muted || by == 0 {
            return;
        }
        self.current[source as usize] = level;
        let at = self.origin + clock.max(0) as u64 * self.rate;
        let sample = (at >> 32) as usize;
        let phase = (at as u32 >> (32 - PHASES.ilog2())) as usize;
        if let Some(changes) = self.changes.get_mut(sample..sample + TAPS) {
            for (change, tap) in changes.iter_mut().zip(&self.steps[phase]) {
                *change += tap * by;
            }
        }
    }

    /// The clock starts again at `clocks` less: everything before is finished. The clock may
    /// already be a little further.
    pub fn finish_frame(&mut self, clocks: i32) {
        if self.muted {
            return;
        }
        let end = self.origin + clocks.max(0) as u64 * self.rate;
        let done = ((end >> 32) as usize).min(LENGTH - TAPS);
        self.origin = end & 0xFFFF_FFFF;
        for change in &self.changes[..done] {
            self.level += change;
            let out = (self.level >> SCALE) - (self.average >> HIGH_PASS);
            self.average += out;
            let sample = out.clamp(-0x8000, 0x7FFF) as i16;
            self.samples.extend([sample, sample]);
        }
        self.changes.copy_within(done.., 0);
        self.changes[LENGTH - done..].fill(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CPU: f64 = 1_789_773.0;
    const FRAME: i32 = 29_781;

    #[test]
    fn a_step_arrives_whole_and_fades() {
        let mut synth = Synth::new(CPU);
        synth.set(Source::Tia, 1000, 10_000);
        synth.finish_frame(FRAME);
        let left: Vec<i16> = synth.samples.iter().step_by(2).copied().collect();
        assert_eq!(left.len(), 798);
        assert!(left[..15].iter().all(|&s| s == 0));
        let peak = *left.iter().max().unwrap();
        assert!((9_000..12_000).contains(&peak), "{peak}");
        assert!(left[797].abs() < 1000, "{}", left[797]);
        assert_eq!(synth.level >> SCALE, 10_000);
    }

    #[test]
    fn frames_join() {
        // The same steps in frames of other lengths give the same samples.
        let run = |frame: i32| {
            let mut synth = Synth::new(CPU);
            let mut start = 0;
            for i in 0..2000 {
                let at = i * 101;
                while at - start >= frame {
                    synth.finish_frame(frame);
                    start += frame;
                }
                synth.set(Source::Tia, at - start, if i % 2 == 0 { 5000 } else { 0 });
            }
            synth.finish_frame(frame);
            synth.samples
        };
        let (a, b) = (run(FRAME), run(10_000));
        let count = a.len().min(b.len()) - 100;
        assert_eq!(a[..count], b[..count]);
    }
}
