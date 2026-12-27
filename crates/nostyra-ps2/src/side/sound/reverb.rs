//! The reverb: echoes that live in sound memory, at half the sample rate. One sample is for
//! the left side, the next one for the right. The formulas are those of the PlayStation
//! before (psx-spx, "SPU Reverb Formula"); the places are finer and the end can be chosen.

use super::envelope::scale;
use super::tables::HALF_RATE;
use super::voice::{SoundRam, BATCH, SOUND_RAM};

/// Samples that the filter on the way in looks back on.
const HEARD: usize = 2 * HALF_RATE.len() - 2;
/// How old the sample in the middle of the filter is.
const MIDDLE: usize = HEARD / 2;
/// The same on the way out, where every other sample is missing.
const MADE: usize = HALF_RATE.len();

#[derive(Clone, PartialEq, Debug)]
pub struct Reverb {
    /// Distances and places, in the order of their registers.
    pub places: [u32; 22],
    /// Volumes, the same.
    pub strengths: [i16; 10],
    /// How loud it is, left and right.
    pub volume: [i16; 2],
    /// Its part of memory, first and last halfword.
    pub start: u32,
    pub end: u32,
    /// The current place from the start on.
    place: u32,
    /// What came in last, and what came out, the newest at the end.
    heard: [[i16; HEARD]; 2],
    made: [[i16; MADE]; 2],
}

kept!(Reverb {
    places,
    strengths,
    volume,
    start,
    end,
    place,
    heard,
    made
});

fn clamp(value: i32) -> i16 {
    value.clamp(-0x8000, 0x7FFF) as i16
}

impl Reverb {
    pub fn new() -> Self {
        Self {
            places: [0; 22],
            strengths: [0; 10],
            volume: [0; 2],
            start: 0,
            end: 0,
            place: 0,
            heard: [[0; HEARD]; 2],
            made: [[0; MADE]; 2],
        }
    }

    pub fn is_possible(&self) -> bool {
        self.start.max(self.end) < SOUND_RAM as u32
    }

    pub fn set_start(&mut self, start: u32) {
        self.start = start % SOUND_RAM as u32;
        self.place = 0;
    }

    fn size(&self) -> u32 {
        (self.end + 1).saturating_sub(self.start).max(1)
    }

    /// Takes what was sent to it on each side, and adds what comes back to `output`.
    /// `is_odd` says whether the first sample is one for the right side.
    pub fn run(
        &mut self,
        count: usize,
        is_odd: bool,
        writes: bool,
        input: &[[i32; BATCH]; 2],
        output: &mut [[i32; BATCH]; 2],
        ram: &mut SoundRam<'_>,
    ) {
        if !writes && self.volume == [0; 2] {
            // Nobody hears it, and nothing stays of it.
            self.heard = [[0; HEARD]; 2];
            self.made = [[0; MADE]; 2];
            for _ in 0..(count + usize::from(is_odd)) / 2 {
                self.advance();
            }
            return;
        }
        let mut heard = [[0; HEARD + BATCH]; 2];
        for ((heard, old), new) in heard.iter_mut().zip(&self.heard).zip(input) {
            heard[..HEARD].copy_from_slice(old);
            for (heard, &new) in heard[HEARD..].iter_mut().zip(new) {
                *heard = clamp(new);
            }
        }
        for i in 0..count {
            let now = usize::from(is_odd) ^ i & 1;
            let window = heard[now][i..=i + HEARD].iter().step_by(2);
            let sum: i32 = window
                .zip(&HALF_RATE)
                .map(|(&sample, &weight)| i32::from(sample) * i32::from(weight))
                .sum();
            let middle = i32::from(heard[now][i + MIDDLE]) << 14;
            let result = self.echo(now, clamp((sum + middle) >> 15), writes, ram);
            let made = &mut self.made[now];
            made.copy_within(1.., 0);
            made[MADE - 1] = result;
            let sum: i32 = made
                .iter()
                .zip(&HALF_RATE)
                .map(|(&sample, &weight)| i32::from(sample) * i32::from(weight))
                .sum();
            let other = self.made[now ^ 1][MADE / 2];
            for (side, sample) in [(now, clamp(sum >> 14)), (now ^ 1, other)] {
                output[side][i] += scale(sample.into(), self.volume[side].into());
            }
            if now == 1 {
                self.advance();
            }
        }
        for (heard, old) in heard.iter().zip(&mut self.heard) {
            old.copy_from_slice(&heard[count..count + HEARD]);
        }
    }

    fn advance(&mut self) {
        self.place = (self.place + 1) % self.size();
    }

    /// A place relative to the current one, minus some halfwords.
    #[inline]
    fn at(&self, offset: u32, back: u32) -> u32 {
        let size = self.size();
        self.start + (self.place % size + offset % size + size - back % size) % size
    }

    /// One step for one side.
    fn echo(&self, side: usize, input: i16, writes: bool, ram: &mut SoundRam<'_>) -> i16 {
        let place = &self.places;
        let volume = |n: usize| i32::from(self.strengths[n]);
        let mut get = |offset: u32, back: u32| i32::from(ram.read(self.at(offset, back)) as i16);
        // Reflections, from the same side and from the other one.
        let input = scale(input.into(), volume(8 + side));
        let mut walls = [(0, 0); 2];
        let sources = [(2 + side, 8 + side), (10 + side, 17 - side)];
        for (wall, (target, source)) in walls.iter_mut().zip(sources) {
            let last = get(place[target], 1);
            let echo = clamp(input + scale(get(place[source], 0), volume(5)) - last);
            let mut value = scale(echo.into(), volume(0)) + last;
            if self.strengths[0] == -0x8000 {
                // A mistake of the hardware.
                value = -value;
            }
            *wall = (place[target], clamp(value));
        }
        if writes {
            for (target, value) in walls {
                ram.write(self.at(target, 0), value as u16);
            }
        }
        let mut get = |offset: u32, back: u32| i32::from(ram.read(self.at(offset, back)) as i16);
        // Early echoes.
        let echoes = [(1, 4), (2, 6), (3, 12), (4, 14)];
        let mut sum = clamp(
            echoes
                .into_iter()
                .map(|(n, source)| scale(get(place[source + side], 0), volume(n)))
                .sum(),
        );
        // Two filters that spread them out.
        for (distance, strength, target) in [(0, 6, 18), (1, 7, 20)] {
            let back = place[distance];
            let target = place[target + side];
            let old = i32::from(ram.read(self.at(target, back)) as i16);
            let new = clamp(i32::from(sum) - scale(old, volume(strength)));
            if writes {
                ram.write(self.at(target, 0), new as u16);
            }
            sum = clamp(scale(new.into(), volume(strength)) + old);
        }
        sum
    }
}
