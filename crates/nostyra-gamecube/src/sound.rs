//! What comes out of the loudspeakers: the sound that a game makes and the one from the
//! disc, always with the same number of samples a second.

use std::collections::VecDeque;

use crate::console::Console;
use crate::model::Model;

/// Samples a second, on both consoles.
pub const RATE: f64 = Model::GameCube.hz() as f64 / Model::GameCube.cycles_at_48() as f64;

/// A buffer of the game's, and when it plays.
struct Block {
    from: u64,
    cycles_per_sample: u64,
    samples: Vec<[i16; 2]>,
}

impl Block {
    fn until(&self) -> u64 {
        self.from + self.cycles_per_sample * self.samples.len() as u64
    }
}

#[derive(Default)]
pub struct Sound {
    model: Model,
    /// Whether somebody listens.
    pub wanted: bool,
    blocks: VecDeque<Block>,
    /// Samples from the disc, from the place `heard` on.
    stream: Vec<[i16; 2]>,
    /// Samples since the start of the machine that were given away.
    heard: u64,
}

impl Sound {
    pub fn of(model: Model) -> Self {
        Self {
            model,
            ..Self::default()
        }
    }

    pub fn add_stream(&mut self, place: u64, sample: [i16; 2]) {
        if self.wanted {
            let at = place.saturating_sub(self.heard) as usize;
            self.stream.resize(at, [0; 2]);
            self.stream.push(sample);
        }
    }

    /// Bytes of the game's sound, the right side first.
    pub fn add_block(&mut self, from: u64, cycles_per_sample: u64, bytes: &[u8]) {
        let samples = bytes.as_chunks::<4>().0;
        let side = |b: [u8; 2]| i16::from_be_bytes(b);
        self.blocks.push_back(Block {
            from,
            cycles_per_sample,
            samples: samples
                .iter()
                .map(|&[a, b, c, d]| [side([c, d]), side([a, b])])
                .collect(),
        });
    }

    /// Nothing from before the state that was loaded is heard.
    pub fn start_over(&mut self, now: u64) {
        self.blocks.clear();
        self.stream.clear();
        self.heard = now / self.model.cycles_at_48();
    }

    fn game(&mut self, time: u64) -> [i16; 2] {
        while self.blocks.front().is_some_and(|b| b.until() <= time) {
            self.blocks.pop_front();
        }
        let Some(block) = self.blocks.front().filter(|b| b.from <= time) else {
            return [0; 2];
        };
        let gone = time - block.from;
        let at = (gone / block.cycles_per_sample) as usize;
        let here = block.samples[at];
        let slow = self.model.cycles_at_32();
        if block.cycles_per_sample != slow {
            return here;
        }
        // Between two samples.
        let more = self.blocks.get(1).and_then(|b| b.samples.first());
        let next = block.samples.get(at + 1).or(more).unwrap_or(&here);
        let part = (gone % slow) as i64;
        let side = |i: usize| {
            let (a, b) = (i64::from(here[i]), i64::from(next[i]));
            (a + (b - a) * part / slow as i64) as i16
        };
        [side(0), side(1)]
    }
}

impl Console {
    /// Appends what is to hear since the last call: left and right in turn.
    pub fn take_sound(&mut self, out: &mut Vec<i16>) {
        self.play_stream();
        let now = self.now();
        let sound = &mut self.sound;
        let step = sound.model.cycles_at_48();
        let until = now / step;
        for (i, place) in (sound.heard..until).enumerate() {
            let game = sound.game(place * step);
            let disc = sound.stream.get(i).copied().unwrap_or_default();
            out.extend([0, 1].map(|side| game[side].saturating_add(disc[side])));
        }
        sound.stream.clear();
        sound.heard = until;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_sound_is_filled_up() {
        let mut sound = Sound::default();
        let [quick, slow] = [
            Model::GameCube.cycles_at_48(),
            Model::GameCube.cycles_at_32(),
        ];
        let bytes: Vec<u8> = [[0u8, 0, 0, 0], [0, 30, 0, 60]].concat();
        sound.add_block(quick, slow, &bytes);
        let heard: Vec<_> = (0..5).map(|i| sound.game(i * quick)).collect();
        // Silence, then 0, two thirds of the way to 60, and the last one until it ends.
        assert_eq!(heard, [[0, 0], [0, 0], [40, 20], [60, 30], [0, 0]]);
    }
}
