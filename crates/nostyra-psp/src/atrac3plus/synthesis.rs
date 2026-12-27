// SPDX-License-Identifier: LGPL-2.1-or-later
//
// ATRAC3+ compatible decoder
// Copyright (c) 2010-2013 Maxim Poliakovski
//
// Ported from FFmpeg n8.0: libavcodec/atrac3plusdsp.c, the gain compensation of
// libavcodec/atrac.c (Copyright (c) 2006-2013 Maxim Poliakovski, Copyright (c) 2006-2008
// Benjamin Larsson) and what libavcodec/atrac3plusdec.c does with a frame. Changed: translated
// to safe Rust; sines, powers and transforms are our own, so that samples are the same on all
// computers; the history of the filter is a row instead of a ring; tones are single precision.

//! Samples out of what a block of ATRAC3+ says.

use std::sync::LazyLock;

use nostyra_core_kit::{StateCodec, StateItem};

use super::stream::{Block, Side, NO_NOISE};
use super::tables::{
    FIRST_FILTER, MANTISSA, NOISE, NOISE_LEVELS, PLACES, POWER_GROUP, SCALE, SECOND_FILTER,
    UNIT_OF_BAND,
};
use super::{Envelope, Gain, Tones, Wave, BAND, BANDS, NOWHERE, SAMPLES, WAVES};
use crate::atrac3::sync_samples;
use crate::cosines::Cosines;
use crate::maths::{exp2, sine};

/// Steps that the filter which joins the bands looks back.
const KEPT: usize = 2 * FIRST_FILTER.len() - 1;
/// Samples in a turn of the table of sines.
const TURN: usize = 2048;
/// The level of a gain that changes nothing.
const NO_GAIN: u8 = 6;
/// Samples until a new gain is reached.
const RAMP: usize = 4;

struct Tables {
    bands: Cosines,
    samples: Cosines,
    sines: [f32; TURN],
    /// Up and down again.
    hann: [f32; 2 * BAND],
    /// The first halves of windows, the plain one and the steep one.
    windows: [[f32; BAND]; 2],
    /// Gains by level.
    gains: [f32; 16],
    /// Steps between them, by their distance and 15 more.
    ramps: [f32; 31],
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    // In quarters of a turn.
    let quarters = |i: usize, turn: usize| 4.0 * i as f32 / turn as f32;
    Tables {
        bands: Cosines::new(BANDS),
        samples: Cosines::new(BAND),
        sines: std::array::from_fn(|i| sine(quarters(i, TURN))),
        hann: std::array::from_fn(|i| (1.0 - sine(quarters(i, 2 * BAND) + 1.0)) * 0.5),
        windows: [
            std::array::from_fn(|i| sine((i as f32 + 0.5) / BAND as f32)),
            std::array::from_fn(|i| match i {
                ..32 => 0.0,
                32..96 => sine((i as f32 - 31.5) / 64.0),
                _ => 1.0,
            }),
        ],
        gains: std::array::from_fn(|i| exp2(f32::from(NO_GAIN) - i as f32)),
        ramps: std::array::from_fn(|i| exp2((15.0 - i as f32) / RAMP as f32)),
    }
});

/// What a side has left from its last block.
pub struct Channel {
    /// The windows of the last block and of the one before it.
    is_steep: [[bool; BANDS]; 2],
    gains: [Gain; BANDS],
    tones: [Tones; BANDS],
    /// The second halves of the transforms, which the next ones are added to.
    rest: [[f32; BAND]; BANDS],
    /// The last steps of the filter.
    steps: [[f32; BANDS]; KEPT],
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            is_steep: [[false; BANDS]; 2],
            gains: [Gain::default(); BANDS],
            tones: [Tones::default(); BANDS],
            rest: [[0.0; BAND]; BANDS],
            steps: [[0.0; BANDS]; KEPT],
        }
    }
}

impl StateItem for Channel {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("is_steep", &mut self.is_steep);
        codec.field("gains", &mut self.gains);
        codec.field("tones", &mut self.tones);
        sync_samples(codec, self.rest.as_flattened_mut());
        sync_samples(codec, self.steps.as_flattened_mut());
        if codec.is_loading() {
            self.gains.iter_mut().for_each(Gain::repair);
            self.tones.iter_mut().for_each(Tones::repair);
        }
    }
}

type Spectrum = [[f32; BAND]; BANDS];

/// Adds noise to a band, where coefficients have few steps.
fn add_noise(
    block: &Block,
    side: usize,
    channels: &[Channel; 2],
    at: usize,
    band: usize,
    to: &mut [f32; SAMPLES],
) {
    let this = &block.sides[side];
    let from = side ^ usize::from(block.is_swapped[band]);
    let level = block.sides[from].noise[usize::from(POWER_GROUP[band])];
    if level == NO_NOISE {
        return;
    }
    let (next, now) = (&block.sides[from].gains[band], &channels[from].gains[band]);
    let level_of = |level: &u8| i32::from(*level) - i32::from(NO_GAIN);
    let first = next.levels().first().map_or(0, |level| -level_of(level));
    let now = now.levels().iter().map(|level| first - level_of(level));
    let next = next.levels().iter().map(|level| -level_of(level));
    let most = now.chain(next).fold(0, i32::max);
    let volume = NOISE_LEVELS[usize::from(level)] / (1 << most) as f32;
    // The two lowest units have none.
    let first = usize::from(UNIT_OF_BAND[band]).max(2);
    for unit in first..UNIT_OF_BAND[band + 1].into() {
        let length = this.word_lengths[unit];
        if length <= 0 {
            continue;
        }
        let volume = this.step(unit) / (1 << length) as f32 * volume;
        let to = &mut to[PLACES[unit].into()..PLACES[unit + 1].into()];
        for (i, to) in to.iter_mut().enumerate() {
            *to += NOISE[(at + i) % NOISE.len()] * volume;
        }
    }
}

impl Side {
    /// What a coefficient of 1 in a unit is worth.
    fn step(&self, unit: usize) -> f32 {
        SCALE[self.scales[unit] as usize] * MANTISSA[self.word_lengths[unit] as usize]
    }
}

/// The coefficients of both sides, by band.
pub fn spectra(block: &Block, channels: &[Channel; 2]) -> [Spectrum; 2] {
    let mut spectra = [[[0.0; BAND]; BANDS]; 2];
    if block.is_muted {
        return spectra;
    }
    let scales = block
        .sides
        .iter()
        .flat_map(|side| &side.scales[..block.used]);
    let noise = scales.sum::<i32>() as usize;
    let count = if block.is_single { 1 } else { 2 };
    for (i, side) in block.sides[..count].iter().enumerate() {
        let mut all = [0.0; SAMPLES];
        for unit in 0..block.used {
            if side.word_lengths[unit] > 0 {
                let step = side.step(unit);
                let range = PLACES[unit].into()..PLACES[unit + 1].into();
                let from = &side.spectrum[range.clone()];
                for (to, &value) in all[range].iter_mut().zip(from) {
                    *to = f32::from(value) * step;
                }
            }
        }
        for band in 0..block.coded {
            let at = (noise + BAND * band) & 0x3FC;
            add_noise(block, i, channels, at, band, &mut all);
        }
        spectra[i].as_flattened_mut().copy_from_slice(&all);
    }
    let [first, second] = &mut spectra;
    for band in 0..block.coded {
        if block.is_swapped[band] {
            std::mem::swap(&mut first[band], &mut second[band]);
        }
        if block.is_negated[band] {
            second[band].iter_mut().for_each(|value| *value = -*value);
        }
    }
    spectra
}

impl Gain {
    /// Adds the new samples to what was left, louder or quieter from place to place. The new
    /// ones have the first gain of the next block in them.
    fn apply(&self, next: &Self, new: &[f32; BAND], rest: &[f32; BAND], to: &mut [f32; BAND]) {
        let tables = &*TABLES;
        let level = next.levels().first().copied().unwrap_or(NO_GAIN);
        let volume = tables.gains[usize::from(level)];
        for ((to, new), rest) in to.iter_mut().zip(new).zip(rest) {
            *to = new * volume + rest;
        }
        let mut at = 0;
        for (i, (&level, &place)) in self.levels().iter().zip(&self.places).enumerate() {
            let next = self.levels().get(i + 1).copied().unwrap_or(NO_GAIN);
            let mut volume = tables.gains[usize::from(level)];
            let ramp = tables.ramps[usize::from(15 + next - level)];
            let end = usize::from(place) * RAMP;
            for to in to.iter_mut().take(end).skip(at) {
                *to *= volume;
            }
            for to in to.iter_mut().take(end + RAMP).skip(at.max(end)) {
                *to *= volume;
                volume *= ramp;
            }
            at = at.max(end + RAMP);
        }
    }
}

/// Where the tones of a band begin and end, in both halves of the time that they are heard.
fn envelope(now: &Tones, next: &Tones) -> Envelope {
    let half = BAND as u8 / 4;
    let is_there = |place: u8| place != NOWHERE;
    let pending = next.pending;
    let start = if is_there(pending.start) && pending.start < pending.stop.min(half) {
        pending.start + half
    } else {
        now.pending.start
    };
    let first = if is_there(start) { start } else { 0 };
    let stop = if is_there(now.pending.stop) && now.pending.stop >= first {
        now.pending.stop
    } else if is_there(pending.stop) {
        pending.stop + half
    } else {
        NOWHERE
    };
    Envelope { start, stop }
}

/// The tones of a band. `from` is 0 in the first half of the time that they are heard, and
/// [`BAND`] in the second one.
fn tones(tones: &Tones, waves: &[Wave; WAVES], is_inverted: bool, from: usize) -> [f32; BAND] {
    let tables = &*TABLES;
    let mut to = [0.0; BAND];
    for wave in &waves[tones.range()] {
        let volume = exp2((f32::from(wave.amplitude) - 3.0) / 4.0);
        let step = usize::from(wave.frequency);
        let mut at = (usize::from(wave.phase) << 6).wrapping_sub((from ^ BAND) * step);
        for to in &mut to {
            *to += tables.sines[at % TURN] * volume;
            at = at.wrapping_add(step);
        }
    }
    if is_inverted {
        to.iter_mut().for_each(|sample| *sample = -*sample);
    }
    let Envelope { start, stop } = tones.current;
    // The volume changes in four steps.
    let steps = [0, 32, 64, 96].map(|i| tables.hann[i]);
    if start != NOWHERE {
        let at = (4 * usize::from(start)).wrapping_sub(from);
        if (1..=BAND).contains(&at) {
            to[..at].fill(0.0);
            if start != stop {
                let parts = to[at..].iter_mut().zip(steps);
                parts.for_each(|(sample, step)| *sample *= step);
            }
        }
    }
    if stop != NOWHERE {
        let at = (4 * (usize::from(stop) + 1)).wrapping_sub(from);
        if (1..=BAND).contains(&at) {
            let parts = to[..at].iter_mut().rev().zip(steps);
            parts.for_each(|(sample, step)| *sample *= step);
            to[at..].fill(0.0);
        }
    }
    to
}

fn fade(samples: &mut [f32; BAND], volumes: &[f32]) {
    for (sample, volume) in samples.iter_mut().zip(volumes) {
        *sample *= volume;
    }
}

impl Channel {
    /// Adds the tones of a band that end here, and those that begin.
    fn add_tones(&self, band: usize, next: &mut Tones, waves: [&Waves; 2], to: &mut [f32; BAND]) {
        let now = &self.tones[band];
        next.current = envelope(now, next);
        let half = BAND as u8 / 4;
        let is_ending = now.count > 0 && now.current.stop >= half;
        let is_starting =
            next.count > 0 && (next.current.start < half || next.current.start == NOWHERE);
        let (up, down) = TABLES.hann.split_at(BAND);
        if is_ending {
            let mut samples = tones(now, &waves[0].waves, waves[0].is_inverted[band], BAND);
            if is_starting || now.current.stop == NOWHERE {
                fade(&mut samples, down);
            }
            to.iter_mut()
                .zip(samples)
                .for_each(|(to, sample)| *to += sample);
        }
        if is_starting {
            let mut samples = tones(next, &waves[1].waves, waves[1].is_inverted[band], 0);
            if is_ending || next.current.start == NOWHERE {
                fade(&mut samples, up);
            }
            to.iter_mut()
                .zip(samples)
                .for_each(|(to, sample)| *to += sample);
        }
    }

    /// The samples of a side.
    pub fn play(
        &mut self,
        block: &Block,
        side: &Side,
        spectrum: &mut Spectrum,
        waves: [&Waves; 2],
    ) -> [i16; SAMPLES] {
        let tables = &*TABLES;
        let mut bands = [[0.0; BAND]; BANDS];
        let mut tones = side.tones;
        for band in 0..block.bands {
            let x = &mut spectrum[band];
            let mut new = [0.0; BAND];
            let mut rest = [0.0; BAND];
            // Most blocks have nothing in the highest bands.
            if band < block.coded {
                // Every other band is upside down.
                if band % 2 == 1 {
                    x.reverse();
                }
                tables.samples.run(x);
                let half = BAND / 2;
                let window = |is_steep: bool| &tables.windows[usize::from(is_steep)];
                let (up, down) = (window(self.is_steep[0][band]), window(side.is_steep[band]));
                // The transform has its samples from the middle on, and mirrors of them.
                for i in 0..half {
                    new[i] = x[half + i] * up[i];
                    new[half + i] = -x[BAND - 1 - i] * up[half + i];
                    rest[i] = -x[half - 1 - i] * down[BAND - 1 - i];
                    rest[half + i] = -x[i] * down[half - 1 - i];
                }
            }
            let next = &side.gains[band];
            self.gains[band].apply(next, &new, &self.rest[band], &mut bands[band]);
            self.rest[band] = rest;
            self.add_tones(band, &mut tones[band], waves, &mut bands[band]);
        }
        self.rest[block.bands..].fill([0.0; BAND]);
        // A band that a block does not have keeps the window from two blocks ago.
        let [last, mut now] = self.is_steep;
        now[..block.bands].copy_from_slice(&side.is_steep[..block.bands]);
        self.is_steep = [now, last];
        self.gains = side.gains;
        self.tones = tones;
        self.join(&bands)
    }

    /// One signal out of the bands.
    fn join(&mut self, bands: &Spectrum) -> [i16; SAMPLES] {
        let tables = &*TABLES;
        let half = BANDS / 2;
        // What the two filters make of each step, the oldest first.
        let mut steps = [[[0.0; BANDS]; 2]; KEPT + BAND];
        let new = (0..BAND).map(|i| {
            let mut step = std::array::from_fn(|band| bands[band][i]);
            tables.bands.run(&mut step);
            step
        });
        let mut kept = [[0.0; BANDS]; KEPT + BAND];
        kept[..KEPT].copy_from_slice(&self.steps);
        kept[KEPT..]
            .iter_mut()
            .zip(new)
            .for_each(|(to, new)| *to = new);
        for (to, step) in steps.iter_mut().zip(&kept) {
            for i in 0..half {
                let (low, high) = (step[half - 1 - i], step[half + i]);
                (to[0][i], to[0][BANDS - 1 - i]) = (low, low);
                (to[1][i], to[1][BANDS - 1 - i]) = (high, high);
            }
        }
        self.steps.copy_from_slice(&kept[BAND..]);
        let mut samples = [0; SAMPLES];
        for (i, to) in samples.as_chunks_mut::<BANDS>().0.iter_mut().enumerate() {
            let mut sums = [0.0; BANDS];
            let filters = FIRST_FILTER.iter().zip(&SECOND_FILTER);
            for (age, (first, second)) in filters.enumerate() {
                let now = &steps[i + KEPT - 2 * age][0];
                let before = &steps[i + KEPT - 2 * age - 1][1];
                for (j, sum) in sums.iter_mut().enumerate() {
                    *sum += now[j] * first[j] + before[j] * second[j];
                }
            }
            // Beyond what fits it is the last number that does.
            *to = sums.map(|sum| (32.0 * sum + 0.5).floor() as i16);
        }
        samples
    }
}

/// The tones of a block, of both sides.
#[derive(Clone)]
pub struct Waves {
    pub waves: [Wave; WAVES],
    /// For the second side.
    pub is_inverted: [bool; BANDS],
}

impl Default for Waves {
    fn default() -> Self {
        Self {
            waves: [Wave::default(); WAVES],
            is_inverted: [false; BANDS],
        }
    }
}
