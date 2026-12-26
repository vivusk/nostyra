//! What comes out of the console: everything that the channels play, added up. A program
//! cannot hear it. What is heard next is in a state, so that there is no gap after loading.

use std::collections::VecDeque;

use nostyra_core_kit::{StateCodec, StateItem};

use crate::clock::SECOND;

pub const RATE: u64 = 44_100;
/// Pairs of samples that may wait. No channel can be further ahead than two of the longest
/// pieces, at the lowest rate.
const MOST: usize = 2 * 65_472 * 6;
/// Those of them that are in a state: 0.19 seconds. Programs that play music in pieces have
/// less than that ahead.
const SAVED: usize = 8192;

/// The number of the pair of samples that is heard at a moment.
pub fn number(time: u64) -> u64 {
    // 441 / 13,320,000 of the time, and to the nearest one.
    const TICKS: u64 = SECOND / 100;
    time / TICKS * 441 + (time % TICKS * 441 + TICKS / 2) / TICKS
}

#[derive(Default)]
pub struct Speaker {
    /// Those that were not heard yet, left and right, from the pair `next` on.
    ahead: VecDeque<[i32; 2]>,
    next: u64,
}

impl Speaker {
    /// Adds a piece that begins at `time`.
    pub fn play(&mut self, time: u64, piece: impl Iterator<Item = [i32; 2]>) {
        let Some(at) = number(time).checked_sub(self.next) else {
            return;
        };
        let at = at.min(MOST as u64) as usize;
        for (i, pair) in (at..MOST).zip(piece) {
            if i >= self.ahead.len() {
                self.ahead.resize(i + 1, [0; 2]);
            }
            for (sum, sample) in self.ahead[i].iter_mut().zip(pair) {
                *sum = sum.saturating_add(sample);
            }
        }
    }

    /// Everything until `time`.
    pub fn listen(&mut self, time: u64, output: &mut Vec<i16>) {
        let count = number(time).saturating_sub(self.next).min(MOST as u64);
        for _ in 0..count {
            let pair = self.ahead.pop_front().unwrap_or_default();
            output.extend(pair.map(|sum| sum.clamp(-0x8000, 0x7FFF) as i16));
        }
        self.next = number(time);
    }

    /// Goes on at another time.
    pub fn go_to(&mut self, time: u64) {
        self.next = number(time);
    }
}

impl StateItem for Speaker {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        // A state always has the same size, and nothing is lost by making one.
        let saved = |i: usize| self.ahead.get(i).copied().unwrap_or_default();
        let mut first: Vec<_> = (0..SAVED).map(saved).collect();
        for pair in &mut first {
            codec.item(pair);
        }
        if codec.is_loading() {
            self.ahead = first.into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_follow_each_other_without_a_gap() {
        let mut speaker = Speaker::default();
        let mut output = Vec::new();
        let mut time = 1_000;
        for piece in 0..200 {
            let values = (0..256).map(|i| [256 * piece + i, 40_000]);
            speaker.play(time, values);
            time += 256 * SECOND / RATE;
            if piece % 3 == 0 {
                speaker.listen(time - 5_000_000, &mut output);
            }
        }
        speaker.listen(time + SECOND, &mut output);
        assert_eq!(output.len() as u64, 2 * (number(time) + RATE));
        for (i, pair) in output.chunks(2).take(200 * 256).enumerate() {
            assert_eq!(pair, [(i as i32).min(0x7FFF) as i16, 0x7FFF]);
        }
        assert!(output[2 * 200 * 256..].iter().all(|&sample| sample == 0));
        // Later than every console, and long before now.
        speaker.play(1 << 60, [[1; 2]].into_iter());
        speaker.play(0, [[1; 2]].into_iter());
        assert!(speaker.ahead.is_empty());
    }
}
