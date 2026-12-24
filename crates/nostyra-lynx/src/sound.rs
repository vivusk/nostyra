//! Mikey's four sound channels: shift registers clocked by counters, each with a volume that
//! is added or subtracted.

use nostyra_core_kit::state_fields;

use crate::synth::Synth;
use crate::timers::{Timers, NEVER, SOUND};

pub const CHANNELS: usize = 4;

/// Of the control register: add the volume up instead of putting it out.
const INTEGRATE: u8 = 0x20;
/// A channel that changes between two levels every so many ticks or faster is far above what
/// anybody can hear. Games silence channels like that.
const INAUDIBLE: i64 = 160;
/// Bits of the shift register.
const LENGTH: i64 = 12;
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
    /// The output as the listener has it, which is not the same for one that is too fast.
    heard: i32,
    ahead: Ahead,
}

state_fields!(Channel: volume, feedback, output, shift, control);

/// The shift register after a clock: the new bit is set if an even number of taps is.
fn shifted(shift: u16, taps: u16) -> u16 {
    /// Whether numbers from 0 to 15 have an even number of ones.
    const EVEN: u16 = 0x9669;
    let fed_back = shift & taps;
    let halves = fed_back ^ fed_back >> 8;
    let nibble = (halves ^ halves >> 4) & 15;
    (shift << 1 | EVEN >> nibble & 1) & 0xFFF
}

/// For every content of the shift register the next eight bits.
#[derive(Default)]
struct Ahead {
    /// The taps that `bits`, if there are any, are for.
    taps: u16,
    bits: Vec<u8>,
}

impl Ahead {
    #[inline]
    fn next_bits(&mut self, shift: u16, taps: u16) -> u8 {
        if self.taps != taps || self.bits.is_empty() {
            self.prepare(taps);
        }
        self.bits.get(usize::from(shift)).copied().unwrap_or(0)
    }

    #[cold]
    fn prepare(&mut self, taps: u16) {
        let run = |shift| (0..8).fold(shift, |shift, _| shifted(shift, taps)) as u8;
        let nothing = run(0);
        // Every bit of the register changes the same bits, whatever the others are.
        let changes: [u8; LENGTH as usize] = std::array::from_fn(|bit| run(1 << bit) ^ nothing);
        self.taps = taps;
        self.bits.clear();
        self.bits.push(nothing);
        for change in changes {
            for shift in 0..self.bits.len() {
                self.bits.push(self.bits[shift] ^ change);
            }
        }
    }
}

impl Channel {
    /// The bits of the shift register that are fed back.
    fn taps(&self) -> u16 {
        let feedback = u16::from(self.feedback);
        feedback & 0x3F | (feedback & 0xC0) << 4 | u16::from(self.control & 0x80)
    }

    /// Fed by its last bit alone the register turns 0 into 1 and back all the time.
    fn alternates(&self, taps: u16) -> bool {
        taps == 1 && self.control & INTEGRATE == 0
    }

    pub fn set_output(&mut self, value: u8) {
        self.output = value as i8;
        self.heard = self.output.into();
    }

    /// Many clocks of a channel that does nothing but shift.
    fn clock_silently(&mut self, taps: u16, mut clocks: i64) {
        const MANY: i64 = 500;
        if clocks >= MANY {
            for _ in 0..clocks / 8 {
                let bits = self.ahead.next_bits(self.shift, taps);
                self.shift = (self.shift << 8 | u16::from(bits)) & 0xFFF;
            }
            clocks &= 7;
        }
        for _ in 0..clocks {
            self.clock(taps);
        }
    }

    fn clock(&mut self, taps: u16) {
        self.shift = shifted(self.shift, taps);
        let bit = self.shift & 1;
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
            if channel.alternates(taps) && period != 0 && period <= INAUDIBLE {
                // Only the last clocks leave a trace, and whether their number is odd.
                let clocks = (clock - at) / period + 1;
                for _ in 0..clocks.min(LENGTH + (clocks & 1)) {
                    channel.clock(taps);
                }
                let by = -std::mem::take(&mut channel.heard);
                synth.step(at, gain.map(|gain| gain * by));
                counter.pass(clock);
                continue;
            }
            let is_silent = channel.volume == 0 && channel.control & INTEGRATE == 0;
            if is_silent && channel.heard == 0 && period != 0 {
                channel.clock_silently(taps, (clock - at) / period + 1);
                counter.pass(clock);
                continue;
            }
            loop {
                channel.clock(taps);
                let output = i32::from(channel.output);
                let by = output - std::mem::replace(&mut channel.heard, output);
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
        channel.heard = channel.output.into();
        self.set_level(synth, clock);
    }

    /// What is not in a save state.
    pub fn resume(&mut self) {
        for channel in &mut self.channels {
            channel.heard = channel.output.into();
        }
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
                level[side] += GAIN * gain * channel.heard;
            }
        }
        synth.set(clock, level);
    }

    /// When the output of a channel changes next.
    pub fn next_change(timers: &Timers, index: usize) -> i64 {
        timers.counters.get(SOUND + index).map_or(NEVER, |c| c.next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A channel that runs until `clock`, in steps of `step` ticks, and what was heard.
    fn play(volume: u8, feedback: u8, control: u8, period: i64, step: i64) -> (Sound, Vec<i16>) {
        const END: i64 = 100_000;
        let (mut sound, mut synth) = (Sound::default(), Synth::new());
        let mut timers = Timers::default();
        let channel = &mut sound.channels[0];
        (channel.volume, channel.feedback, channel.control) = (volume, feedback, control);
        channel.shift = 0x5A3;
        sound.set_level(&mut synth, 0);
        (timers.counters[SOUND].next, timers.counters[SOUND].period) = (period, period);
        for clock in (step..END).step_by(step as usize).chain([END]) {
            sound.play(&mut timers, &mut synth, clock);
        }
        synth.finish(END);
        (sound, synth.samples)
    }

    #[test]
    fn many_clocks_at_once_are_the_same_as_one_by_one() {
        for feedback in [0, 1, 0x1B, 0x34, 0x7E, 0xC1, 0xFF] {
            for (volume, control) in [(0, 0), (90, 0), (0, 0x80), (0x85, 0x80), (3, 0x20)] {
                let (fast, heard) = play(volume, feedback, control, 16, 50_000);
                let (slow, heard_slowly) = play(volume, feedback, control, 16, 16);
                let [fast, slow] = [&fast, &slow].map(|sound| &sound.channels[0]);
                let place = format!("feedback {feedback:02X}, volume {volume}, {control:02X}");
                assert_eq!(
                    (fast.shift, fast.output),
                    (slow.shift, slow.output),
                    "{place}"
                );
                assert!(heard == heard_slowly, "{place}");
            }
        }
    }

    #[test]
    fn a_channel_far_above_hearing_is_silent() {
        let (sound, heard) = play(100, 1, 0, 16, 1000);
        assert_eq!(sound.channels[0].output.unsigned_abs(), 100);
        assert!(heard.iter().all(|&sample| sample == 0));
        let (_, heard) = play(100, 1, 0, 1600, 1000);
        assert!(heard.iter().any(|&sample| sample.unsigned_abs() > 1000));
    }
}
