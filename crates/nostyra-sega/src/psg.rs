//! The sound chip of the 8-bit consoles, also part of the Mega Drive: three square waves
//! and noise.
//!
//! It catches up when it is written to and at the end of a frame.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::step_buffer::StepBuffer;

/// Processor cycles per step of the counters.
const TICK: i32 = 16;
/// 2 dB less per step; the last one is silence.
const LEVELS: [i32; 16] = [
    4150, 3296, 2618, 2080, 1652, 1312, 1042, 828, 658, 522, 415, 330, 262, 208, 165, 0,
];
const NOISE: usize = 3;

/// The noise generator's shift register.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NoiseKind {
    /// Built into Sega's video chips.
    Sega,
    /// Texas Instruments' own chip in the SG-1000.
    Discrete,
}

#[derive(Clone)]
pub struct Psg {
    kind: NoiseKind,
    /// Tone periods; the last entry is the noise control.
    periods: [u16; 4],
    /// Attenuation, 0 to 15.
    volumes: [u8; 4],
    /// Which register the last command byte chose.
    latch: u8,
    /// Ticks until each channel's next change.
    counters: [i32; 4],
    high: [bool; 4],
    noise: u16,
    /// Game Gear: which channels go to which ear, right in the low half.
    pub stereo: u8,
    /// Everything up to here is done.
    clock: i32,
    /// What the listener hears now; not part of the state.
    heard: [[i32; 2]; 4],
}

state_fields!(Psg: periods, volumes, latch, counters, high, noise, stereo, clock);

impl Psg {
    pub fn new(kind: NoiseKind) -> Self {
        Self {
            kind,
            periods: [0; 4],
            volumes: [15; 4],
            latch: 0,
            counters: [1; 4],
            high: [false; 4],
            noise: 0x8000,
            stereo: 0xFF,
            clock: 0,
            heard: [[0; 2]; 4],
        }
    }

    pub fn reset(&mut self) {
        let clock = self.clock;
        *self = Self {
            clock,
            heard: self.heard,
            ..Self::new(self.kind)
        };
    }

    pub fn rebase(&mut self, cycles: i32) {
        self.clock -= cycles;
    }

    pub fn write_stereo(&mut self, value: u8, now: i32, out: Option<&mut StepBuffer>) {
        self.run(now, out);
        self.stereo = value;
    }

    pub fn write(&mut self, value: u8, now: i32, out: Option<&mut StepBuffer>) {
        if value & 0x80 != 0 {
            self.latch = value >> 4 & 7;
        }
        let channel = usize::from(self.latch >> 1);
        if self.latch & 1 != 0 && self.volumes[channel] == value & 0xF {
            return;
        }
        self.run(now, out);
        if self.latch & 1 != 0 {
            self.volumes[channel] = value & 0xF;
        } else if channel == NOISE {
            self.periods[NOISE] = (value & 7).into();
            self.noise = match self.kind {
                NoiseKind::Sega => 0x8000,
                NoiseKind::Discrete => 0x4000,
            };
        } else {
            let old = self.periods[channel];
            self.periods[channel] = if value & 0x80 != 0 {
                old & 0x3F0 | u16::from(value & 0xF)
            } else {
                old & 0xF | u16::from(value & 0x3F) << 4
            };
        }
    }

    /// Ticks between two changes of a channel.
    fn period(&self, channel: usize) -> i32 {
        let tone = |period: u16| match (period, self.kind) {
            (0, NoiseKind::Discrete) => 0x400,
            (period, _) => i32::from(period.max(1)),
        };
        if channel < NOISE {
            return tone(self.periods[channel]);
        }
        match self.periods[NOISE] & 3 {
            3 => tone(self.periods[2]),
            rate => 0x10 << rate,
        }
    }

    /// Up to eight steps of the shift register at once: that many bits come in on the left
    /// before one of them reaches the bits that are fed back.
    #[inline]
    fn shift_noise(&mut self, steps: u32) {
        let (second, length) = match self.kind {
            NoiseKind::Sega => (3, 16),
            NoiseKind::Discrete => (1, 15),
        };
        let white = self.periods[NOISE] & 4 != 0;
        let feedback = self.noise ^ if white { self.noise >> second } else { 0 };
        let new = feedback & ((1 << steps) - 1);
        self.noise = self.noise >> steps | new << (length - steps);
    }

    /// What the channel puts out now.
    fn level(&self, channel: usize) -> [i32; 2] {
        let high = if channel == NOISE {
            self.noise & 1 != 0
        } else {
            // Too high to hear: games use the constant level to play samples.
            self.high[channel] || self.kind == NoiseKind::Sega && self.periods[channel] <= 1
        };
        let level = if high {
            LEVELS[usize::from(self.volumes[channel] & 0xF)]
        } else {
            0
        };
        let ear = |shift: usize| i32::from(self.stereo >> (channel + shift) & 1) * level;
        [ear(4), ear(0)]
    }

    #[inline]
    fn hear(&mut self, channel: usize, clock: i32, out: &mut StepBuffer) {
        let level = self.level(channel);
        let old = std::mem::replace(&mut self.heard[channel], level);
        if level != old {
            out.step(clock, [level[0] - old[0], level[1] - old[1]]);
        }
    }

    /// Catches up to `now`; without `out` nobody listens.
    pub fn run(&mut self, now: i32, mut out: Option<&mut StepBuffer>) {
        let ticks = (now - self.clock) / TICK;
        if let Some(out) = out.as_deref_mut() {
            for channel in 0..4 {
                self.hear(channel, self.clock, out);
            }
        }
        if ticks <= 0 {
            return;
        }
        for channel in 0..4 {
            let period = self.period(channel);
            let silent = self.volumes[channel] == 15
                || channel < NOISE && self.kind == NoiseKind::Sega && period == 1;
            if !silent && out.is_some() {
                let mut at = self.counters[channel];
                while at <= ticks {
                    self.high[channel] = !self.high[channel];
                    if channel == NOISE && self.high[NOISE] {
                        self.shift_noise(1);
                    }
                    if let Some(out) = out.as_deref_mut() {
                        self.hear(channel, self.clock + at * TICK, out);
                    }
                    at += period;
                }
                self.counters[channel] = at - ticks;
            } else if self.counters[channel] > ticks {
                self.counters[channel] -= ticks;
            } else {
                let after = ticks - self.counters[channel];
                let changes = after / period + 1;
                if channel == NOISE {
                    let mut steps = (changes + i32::from(!self.high[NOISE])) as u32 / 2;
                    while steps > 0 {
                        self.shift_noise(steps.min(8));
                        steps -= steps.min(8);
                    }
                }
                self.high[channel] ^= changes & 1 != 0;
                self.counters[channel] = period - after % period;
            }
        }
        self.clock += ticks * TICK;
    }

    /// Values from a damaged state must not make [`run`](Self::run) take ages.
    pub fn sync(&mut self, codec: &mut StateCodec<'_>, now: i32) {
        StateItem::sync(self, codec);
        if codec.is_loading() {
            self.latch &= 7;
            // The Mega Drive's Z80 may be a little ahead.
            self.clock = self.clock.clamp(-0x10_0000, now.max(0) + 0x100);
            for counter in &mut self.counters {
                *counter = (*counter).clamp(1, 0x400);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listening_does_not_change_the_chip() {
        let mut steps = StepBuffer::new(48_000.0, 3_579_545.0, 100_000);
        let commands = [
            0x85, 0x12, 0x90, 0xA1, 0x00, 0xB3, 0xCF, 0x3F, 0xD0, 0xE7, 0xF2, 0x9F, 0xE4, 0xE0,
            0xC2, 0x00, 0xE7, 0xFF, 0xE3, 0xF0, 0xE5,
        ];
        for kind in [NoiseKind::Sega, NoiseKind::Discrete] {
            let (mut heard, mut muted) = (Psg::new(kind), Psg::new(kind));
            for (at, command) in commands.into_iter().cycle().take(2000).enumerate() {
                let now = at as i32 * (211 + at as i32 % 3 * 400);
                let now = now.max(heard.clock);
                heard.write(command, now, Some(&mut steps));
                muted.write(command, now, None);
                let seen = |p: &Psg| (p.counters, p.high, p.noise, p.clock, p.periods);
                assert_eq!(seen(&heard), seen(&muted), "after write {at}");
            }
        }
    }

    #[test]
    fn a_state_keeps_a_clock_that_is_a_little_ahead() {
        let mut chip = Psg::new(NoiseKind::Sega);
        chip.run(64, None);
        let state = |chip: &mut Psg| {
            let mut state = [0; 64];
            chip.sync(&mut StateCodec::save(&mut state, 0, 1), 3);
            state
        };
        let saved = state(&mut chip);
        let mut loaded = Psg::new(NoiseKind::Sega);
        loaded.sync(&mut StateCodec::load(&saved, 0, 1), 3);
        assert_eq!(loaded.clock, 64);
        assert_eq!(state(&mut loaded), saved);
    }
}
