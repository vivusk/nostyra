//! Mikey's four sound channels: shift registers clocked by counters, each with a volume that
//! is added or subtracted.

use nostyra_core_kit::state_fields;

use crate::synth::Synth;
use crate::timers::{Timers, NEVER, SOUND};

pub const CHANNELS: usize = 4;

/// Of the control register: add the volume up instead of putting it out.
const INTEGRATE: u8 = 0x20;
/// Output for one step of volume at full attenuation settings, 16 / 16.
const GAIN: i32 = 2;

#[derive(Default)]
pub struct Channel {
    pub volume: u8,
    /// The first of the two feedback registers; the other bit is in `control`.
    pub feedback: u8,
    pub output: i8,
    pub shift: u16,
    pub control: u8,
}

state_fields!(Channel: volume, feedback, output, shift, control);

impl Channel {
    /// The bits of the shift register that are fed back.
    fn taps(&self) -> u16 {
        let feedback = u16::from(self.feedback);
        feedback & 0x3F | (feedback & 0xC0) << 4 | u16::from(self.control & 0x80)
    }

    fn clock(&mut self, taps: u16) {
        let bit = (self.shift & taps).count_ones() & 1 ^ 1;
        self.shift = (self.shift << 1 | bit as u16) & 0xFFF;
        let volume = self.volume as i8;
        let signed = if bit != 0 {
            volume
        } else {
            volume.saturating_neg()
        };
        self.output = if self.control & INTEGRATE != 0 {
            self.output.saturating_add(signed)
        } else {
            signed
        };
    }
}

#[derive(Default)]
pub struct Sound {
    pub channels: [Channel; CHANNELS],
    /// Left in the upper half, right in the lower.
    pub attenuation: [u8; CHANNELS],
    /// For each channel (0 is the lowest bit) whether attenuation counts, and whether it is
    /// off: left in the upper half, right in the lower.
    pub panning: u8,
    pub stereo: u8,
    /// What each channel adds to the output, by the above.
    gains: [[i32; 2]; CHANNELS],
}

state_fields!(Sound: channels, attenuation, panning, stereo);

impl Sound {
    /// Puts out what happened up to `clock`. The counters of the sound channels go along.
    pub fn play(&mut self, timers: &mut Timers, synth: &mut Synth, clock: i64) {
        let counters = &mut timers.counters[SOUND..];
        for (index, counter) in counters.iter_mut().enumerate() {
            if counter.next > clock {
                continue;
            }
            let channel = &mut self.channels[index];
            let gain = self.gains[index];
            let taps = channel.taps();
            let (mut at, period) = (counter.next, counter.period);
            loop {
                let before = i32::from(channel.output);
                channel.clock(taps);
                let by = i32::from(channel.output) - before;
                if by != 0 {
                    synth.step(at, gain.map(|gain| gain * by));
                }
                if period == 0 {
                    break;
                }
                at += period;
                if at > clock {
                    break;
                }
            }
            counter.pass(clock);
        }
    }

    pub fn clock_by_hand(&mut self, synth: &mut Synth, clock: i64, index: usize) {
        let channel = &mut self.channels[index];
        channel.clock(channel.taps());
        self.set_level(synth, clock);
    }

    /// The output or the settings changed other than by the channels' own work.
    pub fn set_level(&mut self, synth: &mut Synth, clock: i64) {
        let mut level = [0; 2];
        for (index, channel) in self.channels.iter().enumerate() {
            let sides = [0x10 << index, 1 << index];
            let attenuation = self.attenuation[index];
            let amounts = [attenuation >> 4, attenuation & 15];
            for side in 0..2 {
                let gain = if self.stereo & sides[side] != 0 {
                    0
                } else if self.panning & sides[side] != 0 {
                    i32::from(amounts[side])
                } else {
                    16
                };
                self.gains[index][side] = GAIN * gain;
                level[side] += GAIN * gain * i32::from(channel.output);
            }
        }
        synth.set(clock, level);
    }

    /// When the output of a channel changes next.
    pub fn next_change(timers: &Timers, index: usize) -> i64 {
        timers.counters.get(SOUND + index).map_or(NEVER, |c| c.next)
    }
}
