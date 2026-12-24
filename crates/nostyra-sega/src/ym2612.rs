//! The FM sound chip of the Mega Drive: six channels of four operators each.
//!
//! It makes one sample per 144 of its cycles. Channels are worked off one after the other
//! for as many samples as nothing changes for them. Without a listener, only what the
//! program can notice or what matters later goes on: phases, envelopes and timers.

mod channel;
mod envelope;
mod registers;
mod tables;
#[cfg(test)]
mod tests;
mod timers;

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use channel::{converted, Channel};
use envelope::EnvelopeClock;
use timers::Timers;

/// Master clocks per sample.
pub const SAMPLE: i32 = 7 * 144;
/// How long the chip is busy with a write.
const BUSY: i32 = 32 * 6 * 7;
const BUSY_BIT: u8 = 0x80;
/// Samples per step of the slow oscillator.
const LFO_PERIODS: [i32; 8] = [108, 77, 71, 67, 62, 44, 8, 5];

pub struct Ym2612 {
    channels: [Channel; 6],
    timers: Timers,
    /// Everything up to here has been worked off.
    clock: i32,
    busy_until: i32,
    /// Chosen register; from 0x100 on in the second half.
    address: u16,
    /// The upper part of a frequency waits here for the lower one.
    frequency_latch: u8,
    special_latch: u8,
    /// Channel 3: own frequencies for the first three operators, upper bits on top.
    special: [u16; 3],
    special_mode: u8,
    envelopes: EnvelopeClock,
    lfo: u8,
    lfo_step: u8,
    lfo_left: i32,
    dac: u8,
    dac_on: bool,

    /// Only for the ear: the sample played now and changes that are still to come, with
    /// their time.
    dac_heard: u8,
    dac_changes: Vec<(i32, u8)>,
    pub samples: Vec<[i32; 2]>,
}

state_fields!(Ym2612: channels, timers, clock, busy_until, address, frequency_latch,
    special_latch, special, special_mode, envelopes, lfo, lfo_step, lfo_left, dac, dac_on);

impl Ym2612 {
    pub fn new() -> Self {
        Self {
            channels: std::array::from_fn(|_| Channel::new()),
            timers: Timers::default(),
            clock: 0,
            busy_until: 0,
            address: 0,
            frequency_latch: 0,
            special_latch: 0,
            special: [0; 3],
            special_mode: 0,
            envelopes: EnvelopeClock::default(),
            lfo: 0,
            lfo_step: 0,
            lfo_left: LFO_PERIODS[0],
            dac: 0x80,
            dac_on: false,
            dac_heard: 0x80,
            dac_changes: Vec::new(),
            samples: Vec::with_capacity(2048),
        }
    }

    pub fn reset(&mut self) {
        *self = Self {
            clock: self.clock,
            samples: std::mem::take(&mut self.samples),
            ..Self::new()
        };
    }

    pub fn rebase(&mut self, clocks: i32) {
        self.clock -= clocks;
        self.busy_until = self.busy_until.saturating_sub(clocks);
        // Written after the last whole sample.
        for (at, _) in &mut self.dac_changes {
            *at -= clocks;
        }
        self.timers.rebase(clocks);
        self.timers.unheard &= self.special_mode == 2;
    }

    pub fn status(&mut self, now: i32, listening: bool) -> u8 {
        if self.special_mode == 2 {
            // An overflow of the timer is heard.
            self.run(now, listening);
        }
        self.timers.catch_up(now);
        let busy = if now < self.busy_until { BUSY_BIT } else { 0 };
        self.timers.flags() | busy
    }

    pub fn status_stable_until(&self, now: i32) -> i32 {
        let next = self.timers.next_flag();
        if now < self.busy_until {
            next.min(self.busy_until)
        } else {
            next
        }
    }

    /// Works off all samples up to `now`; `listening` says whether somebody wants them.
    pub fn run(&mut self, now: i32, listening: bool) {
        let mut left = (now - self.clock) / SAMPLE;
        while left > 0 {
            let mut count = left;
            if self.lfo & 8 != 0 {
                count = count.min(self.lfo_left);
            }
            if self.special_mode == 2 {
                count = count.min(self.timers.samples_until_overflow(self.clock));
            }
            self.run_block(count, listening);
            left -= count;
            if self.special_mode == 2 {
                // Timer A presses the keys of channel 3.
                self.timers.catch_up(self.clock);
                if std::mem::take(&mut self.timers.unheard) {
                    self.channels[2].press_all();
                }
            }
        }
    }

    /// Samples during which no register and not the slow oscillator changes.
    fn run_block(&mut self, count: i32, listening: bool) {
        let first = self.samples.len();
        if listening {
            self.samples.resize(first + count as usize, [0; 2]);
        }
        let out = &mut self.samples[first..];
        for (number, channel) in self.channels.iter_mut().enumerate() {
            // Samples take the place of the last channel.
            let heard = listening && !(number == 5 && self.dac_on);
            channel.update(self.lfo_step);
            channel.run(count, self.envelopes, heard.then_some(&mut *out));
        }
        self.envelopes.advance(count);
        if listening {
            self.play_dac(first);
        } else {
            self.dac_changes.clear();
            self.dac_heard = self.dac;
        }
        self.clock += count * SAMPLE;
        if self.lfo & 8 != 0 {
            self.lfo_left -= count;
            if self.lfo_left <= 0 {
                self.lfo_left = LFO_PERIODS[usize::from(self.lfo & 7)];
                self.lfo_step = (self.lfo_step + 1) & 0x7F;
                for channel in &mut self.channels {
                    channel.lfo_moved();
                }
            }
        }
    }

    /// Adds the samples that the program writes itself, from `first` on.
    fn play_dac(&mut self, first: usize) {
        let out = &mut self.samples[first..];
        let [left, right] = self.channels[5].ears().map(|on| if on { -1 } else { 0 });
        let mut time = self.clock;
        let mut used = 0;
        let mut out = out.iter_mut();
        while !out.as_slice().is_empty() {
            while let Some(&(at, value)) = self.dac_changes.get(used) {
                if at > time {
                    break;
                }
                self.dac_heard = value;
                used += 1;
            }
            let same = match self.dac_changes.get(used) {
                Some(&(at, _)) => ((at - time + SAMPLE - 1) / SAMPLE).max(1) as usize,
                None => usize::MAX,
            };
            let level = dac_level(self.dac_heard);
            if self.dac_on && level != 0 {
                for sample in out.by_ref().take(same) {
                    sample[0] += level & left;
                    sample[1] += level & right;
                }
            } else if same > out.len() {
                break;
            } else {
                out.nth(same - 1);
            }
            time = time.saturating_add(SAMPLE.saturating_mul(same.min(0x1000) as i32));
        }
        self.dac_changes.drain(..used);
    }

    /// Clears what only the ear notices.
    #[cfg(test)]
    pub fn forget_sound(&mut self) {
        for channel in &mut self.channels {
            channel.forget_sound();
        }
        self.dac_heard = 0;
        self.dac_changes.clear();
    }

    /// What the next samples get from the program, so that a loaded state sounds the same.
    /// No program is further ahead.
    fn dac_ahead(&self) -> [u8; 3] {
        let mut value = self.dac_heard;
        let mut changes = self.dac_changes.iter().peekable();
        [0, 1, 2].map(|sample| {
            let time = self.clock + sample * SAMPLE;
            while let Some(&(_, new)) = changes.next_if(|(at, _)| *at <= time) {
                value = new;
            }
            value
        })
    }

    /// A long copy may have taken `now` far into the next frame, which starts at 0.
    pub fn sync(&mut self, codec: &mut StateCodec<'_>, now: i32) {
        StateItem::sync(self, codec);
        let mut ahead = [0; 3];
        if !codec.is_loading() {
            ahead = self.dac_ahead();
        }
        codec.field("dac_ahead", &mut ahead);
        if codec.is_loading() {
            self.clock = self.clock.clamp(-2 * SAMPLE, now + SAMPLE);
            // The Z80 may be a little ahead.
            self.busy_until = self.busy_until.min(now + 2 * BUSY);
            self.address &= 0x1FF;
            self.special_mode &= 3;
            self.lfo &= 0xF;
            self.lfo_step &= 0x7F;
            self.lfo_left = self.lfo_left.clamp(1, 108);
            self.envelopes.limit();
            self.timers.limit(now);
            for channel in &mut self.channels {
                channel.limit();
            }
            self.dac_heard = ahead[0];
            self.dac_changes.clear();
            for (sample, pair) in (1..).zip(ahead.windows(2)) {
                if pair[0] != pair[1] {
                    let time = self.clock + sample * SAMPLE;
                    self.dac_changes.push((time, pair[1]));
                }
            }
        }
    }
}

fn dac_level(value: u8) -> i32 {
    converted((i32::from(value) - 0x80) << 6)
}
