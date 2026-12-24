//! Turns steps of the sound level into samples without aliasing.
//!
//! The channels make square-edged waves far finer than the output rate. Each edge is added
//! as a short band-limited step at its exact time; adding everything up gives the samples.
//! Whole numbers only, so that the sound is the same on every platform.
//!
//! Nothing here is in a save state. The output goes on from where it was when a state is
//! loaded, and the next levels are steps from there: none, if it is the same moment.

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
/// Room for a frame (at most 960 samples on PAL) and for how far the CPU runs past it.
const LENGTH: usize = 2048;
/// The console's output lets no direct current through: about 30 Hz.
const HIGH_PASS: u32 = 8;

/// What is added up.
#[derive(Clone, Copy)]
pub enum Source {
    Pulses,
    Others,
    Expansion,
}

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

pub struct Synth {
    steps: &'static Steps,
    changes: Box<[i32; LENGTH]>,
    /// Samples per CPU cycle and the place of clock 0 in `changes`, both as 32.32.
    rate: u64,
    origin: u64,
    /// `origin` after the last frame that was heard.
    heard_origin: u64,
    /// As last set for each source.
    levels: [i32; 3],
    /// A state was loaded after the last frame that was heard.
    loaded: bool,
    level: i32,
    /// The slow average that the high pass takes away, with `HIGH_PASS` more bits.
    average: i32,
    muted: bool,
    pub samples: Vec<i16>,
}

impl Synth {
    pub fn new(cpu_hz: f64) -> Self {
        Self {
            steps: steps(),
            changes: Box::new([0; LENGTH]),
            rate: (SAMPLE_RATE / cpu_hz * (1u64 << 32) as f64) as u64,
            origin: 0,
            heard_origin: 0,
            levels: [0; 3],
            loaded: false,
            level: 0,
            average: 0,
            muted: false,
            samples: Vec::with_capacity(2 * LENGTH),
        }
    }

    #[inline(always)]
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// Sound on or off. While it is off, everything here stays as it was last heard.
    pub fn set_muted(&mut self, muted: bool) {
        if self.muted && !muted {
            if self.loaded {
                // Back where it stopped, or somewhere else altogether.
                self.origin = self.heard_origin;
            } else {
                // The sound of the frames in between is missing: start from silence.
                self.changes.fill(0);
                self.levels = [0; 3];
                (self.level, self.average) = (0, 0);
            }
        }
        self.muted = muted;
    }

    #[cfg(test)]
    pub fn level_of(&self, source: Source) -> i32 {
        self.levels[source as usize]
    }

    pub fn state_loaded(&mut self) {
        self.loaded = true;
    }

    /// The level of a source from this clock of the frame on.
    #[inline(always)]
    pub fn set(&mut self, source: Source, clock: i32, level: i32) {
        if self.muted {
            return;
        }
        let by = level - self.levels[source as usize];
        if by == 0 {
            return;
        }
        let at = self.origin + clock.max(0) as u64 * self.rate;
        let sample = (at >> 32) as usize;
        let phase = (at as u32 >> (32 - PHASES.ilog2())) as usize;
        // If a damaged state leaves no room, the level is set later.
        if let Some(changes) = self.changes.get_mut(sample..sample + TAPS) {
            for (change, tap) in changes.iter_mut().zip(&self.steps[phase]) {
                *change += tap * by;
            }
            self.levels[source as usize] = level;
        }
    }

    /// The clock starts again at `cycles` less: everything before is finished. The clock may
    /// already be a little further.
    pub fn finish_frame(&mut self, cycles: i32) {
        let end = self.origin + cycles.max(0) as u64 * self.rate;
        let done = ((end >> 32) as usize).min(LENGTH - TAPS);
        self.origin = end & 0xFFFF_FFFF;
        if self.muted {
            return;
        }
        (self.heard_origin, self.loaded) = (self.origin, false);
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
        synth.set(Source::Pulses, 1000, 10_000);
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
                synth.set(
                    Source::Pulses,
                    at - start,
                    if i % 2 == 0 { 5000 } else { 0 },
                );
            }
            synth.finish_frame(frame);
            synth.samples
        };
        let (a, b) = (run(FRAME), run(10_000));
        let count = a.len().min(b.len()) - 100;
        assert_eq!(a[..count], b[..count]);
    }

    /// Only damaged states bring the clock that far. The step must not be missing for ever.
    #[test]
    fn a_step_without_room_is_made_up_for() {
        let mut synth = Synth::new(CPU);
        synth.set(Source::Pulses, 10 * FRAME, 10_000);
        synth.finish_frame(FRAME);
        assert_eq!(synth.level, 0);
        synth.set(Source::Pulses, 1000, 10_000);
        synth.finish_frame(FRAME);
        assert_eq!(synth.level >> SCALE, 10_000);
        synth.set(Source::Pulses, 1000, 0);
        synth.finish_frame(FRAME);
        assert_eq!(synth.level, 0);
    }
}
