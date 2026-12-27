// SPDX-License-Identifier: LGPL-2.1-or-later
//
// ATRAC3+ compatible decoder
// Copyright (c) 2010-2013 Maxim Poliakovski
//
// Ported from FFmpeg n8.0: libavcodec/atrac3plusdec.c and libavcodec/atrac3plus.h. Changed:
// translated to safe Rust; one or two sides only; samples of 16 bits; what is left of a block
// can be saved; after a block that cannot be read the last one ends as it should.

//! Music in ATRAC3+: 2048 samples of one or two sides out of a block of bytes.
//!
//! The files in this folder are a port of FFmpeg's decoder and have its licence, the GNU Lesser
//! General Public License, version 2.1 or later (LICENSE.LGPL-2.1.txt beside this file).
//!
//! What comes from a stream is not trusted: every count has a limit, and a block that cannot
//! be read is silent. There are only sums and products of `f32`, which IEEE 754 defines
//! exactly, so that samples are the same everywhere.

#[cfg(test)]
#[path = "../../tests/atrac3plus/mod.rs"]
pub(crate) mod pieces;
mod stream;
mod synthesis;
mod tables;
#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests;

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::h264::Trouble;
use stream::Block;
use synthesis::{spectra, Channel, Waves};
#[cfg(test)]
use {Decoder as PlusDecoder, SAMPLES as PLUS_SAMPLES};

/// Bands, the samples that a block has of each, and those of a side.
const BANDS: usize = 16;
const BAND: usize = 128;
pub const SAMPLES: usize = BANDS * BAND;
/// Tones in a block, of both sides.
const WAVES: usize = 48;

/// Where the volume of a band changes.
#[derive(Clone, Copy, Default)]
struct Gain {
    count: u8,
    levels: [u8; 7],
    /// In units of 4 samples.
    places: [u8; 7],
}

state_fields!(Gain: count, levels, places);

impl Gain {
    fn levels(&self) -> &[u8] {
        &self.levels[..self.count.into()]
    }

    /// Brings numbers of a damaged state back to where they can be.
    fn repair(&mut self) {
        self.count = self.count.min(7);
        self.levels.iter_mut().for_each(|level| *level &= 15);
        self.places.iter_mut().for_each(|place| *place &= 31);
    }
}

/// There is no such place in an [`Envelope`].
const NOWHERE: u8 = u8::MAX;

/// Where tones begin and end, in units of 4 samples.
#[derive(Clone, Copy)]
struct Envelope {
    start: u8,
    stop: u8,
}

state_fields!(Envelope: start, stop);

/// The tones of a band.
#[derive(Clone, Copy)]
struct Tones {
    /// What this block says, and what comes out of it and the one before.
    pending: Envelope,
    current: Envelope,
    /// How many tones there are, and the first one.
    count: u8,
    first: u8,
}

state_fields!(Tones: pending, current, count, first);

impl Default for Tones {
    fn default() -> Self {
        Self {
            pending: Envelope {
                start: NOWHERE,
                stop: NOWHERE,
            },
            current: Envelope {
                start: NOWHERE,
                stop: 0,
            },
            count: 0,
            first: 0,
        }
    }
}

impl Tones {
    fn range(&self) -> std::ops::Range<usize> {
        self.first.into()..(self.first + self.count).into()
    }

    fn repair(&mut self) {
        self.first = self.first.min(WAVES as u8);
        self.count = self.count.min(WAVES as u8 - self.first);
        for place in [&mut self.pending.start, &mut self.pending.stop] {
            if *place != NOWHERE {
                *place &= 31;
            }
        }
        for place in [&mut self.current.start, &mut self.current.stop] {
            if *place != NOWHERE {
                *place &= 63;
            }
        }
    }
}

/// A tone.
#[derive(Clone, Copy, Default)]
struct Wave {
    /// In 1/2048 of a turn for each sample.
    frequency: u16,
    amplitude: u8,
    /// In 1/32 of a turn.
    phase: u8,
}

state_fields!(Wave: frequency, amplitude, phase);

/// What is left of the last blocks.
#[derive(Default)]
pub struct Decoder {
    channels: [Channel; 2],
    waves: Waves,
}

impl StateItem for Decoder {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("channels", &mut self.channels);
        codec.field("waves", &mut self.waves.waves);
        codec.field("is_inverted", &mut self.waves.is_inverted);
        if codec.is_loading() {
            for wave in &mut self.waves.waves {
                wave.amplitude &= 63;
            }
        }
    }
}

impl Decoder {
    /// The next samples. If the block cannot be read there are some as well: the end of the
    /// last ones. A single side is heard on both.
    pub fn decode(
        &mut self,
        is_single: bool,
        block: &[u8],
    ) -> (Result<(), Trouble>, [[i16; 2]; SAMPLES]) {
        let (block, result) = match Block::read(is_single, block) {
            Ok(block) => (block, Ok(())),
            Err(trouble) => (Block::silent(is_single), Err(trouble)),
        };
        let mut spectra = spectra(&block, &self.channels);
        let new = Waves {
            waves: block.waves,
            is_inverted: block.is_inverted,
        };
        let mut play = |side: usize, waves: [&Waves; 2]| {
            self.channels[side].play(&block, &block.sides[side], &mut spectra[side], waves)
        };
        // Only the second side can be upside down.
        let upright = [&self.waves, &new].map(|waves| Waves {
            is_inverted: [false; BANDS],
            ..waves.clone()
        });
        let left = play(0, upright.each_ref());
        let samples = if is_single {
            left.map(|sample| [sample; 2])
        } else {
            let right = play(1, [&self.waves, &new]);
            std::array::from_fn(|i| [left[i], right[i]])
        };
        self.waves = new;
        (result, samples)
    }
}
