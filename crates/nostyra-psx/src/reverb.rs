//! The reverb: echoes that live in sound memory, at half the sample rate. One sample is for
//! the left side, the next one for the right.

use nostyra_core_kit::state_fields;

use crate::envelope::scale;
use crate::sound_tables::HALF_RATE;
use crate::voice::{SoundRam, BATCH, SOUND_RAM};

/// Samples that the filter on the way in looks back on.
const HEARD: usize = 2 * HALF_RATE.len() - 2;
/// How old the sample in the middle of the filter is.
const MIDDLE: usize = HEARD / 2;
/// The same on the way out, where every other sample is missing.
const MADE: usize = HALF_RATE.len();

pub struct Reverb {
    /// The settings, as they are written.
    pub registers: [u16; 32],
    /// How loud it is, left and right.
    pub volume: [i16; 2],
    /// Where its part of memory starts, in units of 8 bytes. It goes to the end.
    pub start: u16,
    /// The current place there, as halfwords.
    place: u32,
    /// What came in last, and what came out, the newest at the end.
    heard: [[i16; HEARD]; 2],
    made: [[i16; MADE]; 2],
}
state_fields!(Reverb: registers, volume, start, place, heard, made);

fn clamp(value: i32) -> i16 {
    value.clamp(-0x8000, 0x7FFF) as i16
}

impl Reverb {
    pub fn new() -> Self {
        Self {
            registers: [0; 32],
            volume: [0; 2],
            start: 0,
            place: 0,
            heard: [[0; HEARD]; 2],
            made: [[0; MADE]; 2],
        }
    }

    pub fn set_start(&mut self, start: u16) {
        self.start = start;
        self.place = u32::from(start) * 4;
    }

    pub fn repair(&mut self) {
        self.place %= SOUND_RAM as u32;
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
        let next = (self.place + 1) % SOUND_RAM as u32;
        self.place = next.max(u32::from(self.start) * 4);
    }

    /// A place relative to the current one, in units of 8 bytes, minus some halfwords.
    #[inline]
    fn at(&self, offset: u16, back: u32) -> u32 {
        let start = u32::from(self.start) * 4;
        let size = SOUND_RAM as u32 - start;
        let mut at = self.place - start.min(self.place) + u32::from(offset) * 4 + size - back;
        if at >= size {
            at -= size;
            if at >= size {
                at %= size;
            }
        }
        start + at
    }

    /// One step for one side.
    fn echo(&self, side: usize, input: i16, writes: bool, ram: &mut SoundRam<'_>) -> i16 {
        let r = &self.registers;
        let volume = |n: usize| i32::from(r[n] as i16);
        let mut get = |offset: u16, back: u32| i32::from(ram.read(self.at(offset, back)) as i16);
        // Reflections, from the same side and from the other one.
        let input = scale(input.into(), volume(30 + side));
        let mut walls = [(0, 0); 2];
        let sources = [(10 + side, 16 + side), (18 + side, 25 - side)];
        for (wall, (target, source)) in walls.iter_mut().zip(sources) {
            let last = get(r[target], 1);
            let echo = clamp(input + scale(get(r[source], 0), volume(7)) - last);
            let mut value = scale(echo.into(), volume(2)) + last;
            if r[2] == 0x8000 {
                // A mistake of the hardware.
                value = -value;
            }
            *wall = (r[target], clamp(value));
        }
        if writes {
            for (target, value) in walls {
                ram.write(self.at(target, 0), value as u16);
            }
        }
        let mut get = |offset: u16, back: u32| i32::from(ram.read(self.at(offset, back)) as i16);
        // Early echoes.
        let echoes = [(3, 12), (4, 14), (5, 20), (6, 22)];
        let mut sum = clamp(
            echoes
                .into_iter()
                .map(|(n, source)| scale(get(r[source + side], 0), volume(n)))
                .sum(),
        );
        // Two filters that spread them out.
        for (distance, strength, target) in [(0, 8, 26), (1, 9, 28)] {
            let back = u32::from(r[distance]) * 4 % SOUND_RAM as u32;
            let target = r[target + side];
            let old = i32::from(ram.read(self.behind(target, back)) as i16);
            let new = clamp(i32::from(sum) - scale(old, volume(strength)));
            if writes {
                ram.write(self.at(target, 0), new as u16);
            }
            sum = clamp(scale(new.into(), volume(strength)) + old);
        }
        sum
    }

    /// Like [`at`](Self::at), but `back` may be larger than the reverb's part of memory.
    fn behind(&self, offset: u16, back: u32) -> u32 {
        let size = SOUND_RAM as u32 - u32::from(self.start) * 4;
        self.at(offset, back % size)
    }
}
