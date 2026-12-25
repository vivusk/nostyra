//! The mixer and its registers.
//!
//! It is behind the processors, and catches up whenever somebody looks at a register, and
//! after some lines. Everything happens the same way whether anybody listens or not.

use nostyra_core_kit::state_fields;

use crate::console::{Console, ARM7};
use crate::memory::Memory;
use crate::sound_capture::Capture;
use crate::sound_channel::{share, Channel, TICKS};

const CHANNELS: usize = 16;
/// Cycles of a sample of the output, and of a tick of the channels' timers.
pub const SAMPLE: u64 = TICKS as u64 * TICK;
const TICK: u64 = 4;
/// The most samples that are mixed in one go. Captured sound can be played again after so
/// many samples at the earliest.
pub const BATCH: usize = 16;

/// Bits of SOUNDCNT.
const ENABLED: u32 = 1 << 15;

pub type Line = [i32; BATCH];

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Sound {
    channels: [Channel; CHANNELS],
    /// SOUNDCNT and SOUNDBIAS.
    control: u32,
    pub bias: u32,
    pub captures: [Capture; 2],
    /// Everything before is mixed.
    time: u64,
}

state_fields!(Sound: channels, control, bias, captures, time);

/// What comes out of the mixer, left and right, and what goes to the captures. With 8
/// fraction bits.
#[derive(Default)]
struct Mixed {
    output: [Line; 2],
    captured: [Line; 2],
}

fn add(target: &mut Line, source: &Line, share: i32) {
    for (sum, level) in target.iter_mut().zip(source) {
        *sum += (level * share) >> 7;
    }
}

impl Sound {
    pub fn read(&self, offset: u32) -> u32 {
        match offset {
            // The other registers can only be written.
            0x400..=0x4FF if offset & 15 == 0 => {
                self.channels[(offset >> 4 & 15) as usize].control()
            }
            0x500 => self.control,
            0x504 => self.bias,
            0x508 => self.captures[0].control | self.captures[1].control << 8,
            0x510 => self.captures[0].target,
            0x518 => self.captures[1].target,
            _ => 0,
        }
    }

    pub fn write(&mut self, offset: u32, value: u32, mask: u32, now: u64) {
        let ago = (now.saturating_sub(self.time) / TICK).min(TICKS.into()) as u32;
        let put = |target: &mut u32, allowed: u32| {
            *target = (*target & !mask | value & mask) & allowed;
        };
        match offset {
            0x400..=0x4FF => {
                self.channels[(offset >> 4 & 15) as usize].write(offset, value, mask, ago);
            }
            0x500 => put(&mut self.control, 0xBF7F),
            0x504 => put(&mut self.bias, 0x3FF),
            0x508 => {
                for (unit, capture) in self.captures.iter_mut().enumerate() {
                    let period = self.channels[2 * unit + 1].period();
                    capture.write_control(value >> (8 * unit), mask >> (8 * unit), period + ago);
                }
            }
            0x510..=0x51F => {
                let capture = &mut self.captures[(offset >> 3 & 1) as usize];
                if offset & 4 == 0 {
                    put(&mut capture.target, 0x07FF_FFFC);
                } else {
                    put(&mut capture.length, 0xFFFF);
                }
            }
            _ => {}
        }
    }

    pub fn repair(&mut self, line_start: u64, latest: u64) {
        self.channels.iter_mut().for_each(Channel::repair);
        self.captures.iter_mut().for_each(Capture::repair);
        self.bias &= 0x3FF;
        // Behind by some lines at most, or as far as the processor that used it last.
        self.time = self
            .time
            .clamp(line_start.saturating_sub(64 * SAMPLE), latest);
    }

    /// The next samples of all channels.
    fn mix(&mut self, memory: &Memory, count: usize) -> Mixed {
        let mut sides = [Line::default(); 2];
        // The first four can take other ways.
        let mut first = [Line::default(); 4];
        let mut was_active = [false; 4];
        for (number, channel) in self.channels.iter_mut().enumerate() {
            if channel.is_silent() {
                continue;
            }
            let mut line = Line::default();
            let is_active = channel.is_active();
            channel.play(number, memory, &mut line[..count]);
            if let Some(kept) = first.get_mut(number) {
                (*kept, was_active[number]) = (line, is_active);
                continue;
            }
            for (side, share) in sides.iter_mut().zip(channel.panning()) {
                add(side, &line, share);
            }
        }

        let mut mixed = Mixed::default();
        // Channels 1 and 3 can go to the output directly.
        let mut direct = [[Line::default(); 2]; 2];
        for (unit, capture) in self.captures.iter().enumerate() {
            let (a, b) = (2 * unit, 2 * unit + 1);
            let is_added = capture.adds();
            let is_mixed = self.control >> (12 + unit) & 1 == 0;
            mixed.captured[unit] = capture.combine(&first[a], &first[b]);
            if is_added && is_mixed && was_active[a] {
                let added = first[b];
                add(&mut first[a], &added, 128);
            }
            for side in 0..2 {
                let shares = [a, b].map(|channel| self.channels[channel].panning()[side]);
                add(&mut sides[side], &first[a], shares[0]);
                if !is_added {
                    add(&mut direct[unit][side], &first[b], shares[1]);
                    if is_mixed {
                        add(&mut sides[side], &first[b], shares[1]);
                    }
                }
            }
        }
        for (unit, capture) in self.captures.iter().enumerate() {
            if !capture.takes_channel() {
                mixed.captured[unit] = sides[unit].map(|sum| sum.clamp(-0x80_0000, 0x7F_FFFF));
            }
        }
        for side in 0..2 {
            let source = self.control >> (8 + 2 * side) & 3;
            if source == 0 {
                mixed.output[side] = sides[side];
            }
            for (unit, direct) in direct.iter().enumerate() {
                if source >> unit & 1 != 0 {
                    add(&mut mixed.output[side], &direct[side], 128);
                }
            }
        }
        mixed
    }

    /// The hardware gives 10 bits; the 6 below them are kept.
    fn finish(&self, level: i32) -> i16 {
        let level = ((level >> 4) * share(self.control)) >> 11;
        // It is clipped after the bias was added, which itself is not heard.
        let bias = self.bias as i32;
        let level = level.clamp(-bias << 6, ((0x3FF - bias) << 6) + 63);
        level.clamp(i16::MIN.into(), i16::MAX.into()) as i16
    }
}

impl Console {
    pub(crate) fn catch_up_sound(&mut self, now: u64) {
        let mut samples = now.saturating_sub(self.sound.time) / SAMPLE;
        let is_on = self.sound.control & ENABLED != 0;
        while samples > 0 {
            let count = (samples as usize).min(BATCH);
            samples -= count as u64;
            self.sound.time += count as u64 * SAMPLE;
            let mixed = self.sound.mix(&self.memory, count);
            for unit in 0..2 {
                self.capture_sound(unit, &mixed.captured[unit][..count]);
            }
            if self.is_heard {
                let [left, right] = &mixed.output;
                for pair in left.iter().zip(right).take(count) {
                    let pair =
                        [pair.0, pair.1].map(
                            |&level| {
                                if is_on {
                                    self.sound.finish(level)
                                } else {
                                    0
                                }
                            },
                        );
                    self.audio.extend_from_slice(&pair);
                }
            }
        }
    }

    /// Writes down what a capture hears.
    fn capture_sound(&mut self, unit: usize, levels: &[i32]) {
        let period = self.sound.channels[2 * unit + 1].period();
        for &level in levels {
            let mut left = TICKS;
            while let Some((address, value)) =
                self.sound.captures[unit].take(level, &mut left, period)
            {
                // Only plain memory: registers would lead back here.
                if !matches!(address >> 24, 2 | 3) {
                    continue;
                }
                let [low, high] = value.to_le_bytes();
                if self.sound.captures[unit].has_bytes() {
                    self.store_any::<ARM7, 1>(address, [high], 0);
                } else {
                    self.store_any::<ARM7, 2>(address, [low, high], 0);
                }
            }
        }
    }
}
