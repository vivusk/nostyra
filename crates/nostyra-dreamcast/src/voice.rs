//! One of the 64 channels of the sound chip: reads samples, and gives them a pitch, a filter
//! and a volume that change over time.
//!
//! Volumes are attenuations in steps of 3/32 dB, so 64 steps halve a sample. Everything is
//! done with whole numbers.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::aica::{SoundRam, SOUND_RAM};

/// Attenuation at which nothing is left, and the one from which an attack rises.
const SILENT: u32 = 0x3FF;
const ATTACK_FROM: u32 = 0x280;

/// 2^(-i/64), times 65536.
const LEVELS: [u32; 64] = {
    let mut levels = [0; 64];
    // 2^(-1/64), times 2^62.
    let step: u128 = 4_562_008_997_483_360_256;
    let mut value: u128 = 1 << 62;
    let mut i = 0;
    while i < 64 {
        levels[i] = (((value >> 45) + 1) >> 1) as u32;
        value = (value * step) >> 62;
        i += 1;
    }
    levels
};

/// What an attenuation leaves of 65536.
#[inline(always)]
pub fn gain(attenuation: u32) -> i32 {
    if attenuation >= SILENT {
        return 0;
    }
    (LEVELS[attenuation as usize & 63] >> (attenuation >> 6)) as i32
}

/// The gain for a level of 0 to 15 in steps of 3 dB, where 0 is silence.
pub fn send_gain(level: u32) -> i32 {
    match level & 15 {
        0 => 0,
        level => gain((15 - level) * 32),
    }
}

/// Gains to the left and the right. The lower four bits turn one side down.
pub fn pan_gains(level: u32, pan: u32) -> [i32; 2] {
    let near = send_gain(level);
    let far = match pan & 15 {
        15 => 0,
        _ if level & 15 == 0 => 0,
        steps => gain((15 - (level & 15) + steps) * 32),
    };
    if pan & 16 != 0 {
        [near, far]
    } else {
        [far, near]
    }
}

/// Samples per step of the slow oscillator, which has 256 steps.
const SLOW_STEPS: [u32; 32] = [
    1020, 892, 764, 636, 508, 444, 380, 316, 252, 220, 188, 156, 124, 108, 92, 76, 60, 52, 44, 36,
    28, 24, 20, 16, 12, 10, 8, 6, 4, 3, 2, 1,
];

/// How ADPCM changes its step, in 256ths, by the size of a sample.
const ADPCM_STEPS: [i32; 8] = [230, 230, 230, 230, 307, 409, 512, 614];

mod format {
    pub const WIDE: u32 = 0;
    pub const BYTES: u32 = 1;
    /// ADPCM that begins its loop as it did the first time.
    pub const ADPCM: u32 = 2;
}

mod phase {
    pub const ATTACK: u8 = 0;
    pub const DECAY: u8 = 1;
    pub const SUSTAIN: u8 = 2;
    pub const RELEASE: u8 = 3;
}

/// The registers of a channel, taken apart.
pub struct Settings {
    format: u32,
    is_noise: bool,
    loops: bool,
    start: u32,
    loop_start: u32,
    end: u32,
    /// Rates of the four phases, for the volume and for the filter; 0 stands still.
    volume_rates: [u32; 4],
    filter_rates: [u32; 4],
    decay_level: u32,
    /// The attack lasts until the loop begins.
    follows_loop: bool,
    /// Samples per output sample, times 1024.
    pitch: u32,
    slow_step: u32,
    pitch_wave: (u32, u32),
    volume_wave: (u32, u32),
    attenuation: u32,
    gains: [i32; 2],
    /// Where and how loud it goes to the effects.
    pub lane: (usize, i32),
    cutoffs: Option<[u32; 5]>,
    resonance: i32,
}

/// The volume moves by this much in 32768ths of a step per sample, and the filter by twice as
/// much.
fn speed(rate: u32) -> u32 {
    match rate {
        0 | 1 => 0,
        rate => (4 + (rate & 3)) << (rate >> 2),
    }
}

impl Settings {
    pub fn new(r: &[u16]) -> Self {
        let r = |i: usize| u32::from(r.get(i).copied().unwrap_or(0));
        let octave = (r(6) >> 11 & 15) as i32;
        let octave = if octave >= 8 { octave - 16 } else { octave };
        let fraction = r(6) & 0x3FF;
        let scaling = r(5) >> 10 & 15;
        let shift = if scaling == 15 {
            0
        } else {
            (scaling as i32 + octave) * 2 + (fraction >> 9) as i32
        };
        let rate = |value: u32| match value & 31 {
            0 => 0,
            value => (value as i32 * 2 + shift).clamp(0, 63) as u32,
        };
        let unpitched = 1024 + fraction;
        Self {
            format: r(0) >> 7 & 3,
            is_noise: r(0) >> 10 & 1 != 0,
            loops: r(0) >> 9 & 1 != 0,
            start: (r(0) & 0x7F) << 16 | r(1),
            loop_start: r(2),
            end: r(3),
            volume_rates: [rate(r(4)), rate(r(4) >> 6), rate(r(4) >> 11), rate(r(5))],
            filter_rates: [rate(r(16) >> 8), rate(r(16)), rate(r(17) >> 8), rate(r(17))],
            decay_level: r(5) >> 5 & 31,
            follows_loop: r(5) >> 14 & 1 != 0,
            pitch: if octave >= 0 {
                unpitched << octave
            } else {
                unpitched >> -octave
            },
            slow_step: SLOW_STEPS[r(7) as usize >> 10 & 31],
            pitch_wave: (r(7) >> 8 & 3, r(7) >> 5 & 7),
            volume_wave: (r(7) >> 3 & 3, r(7) & 7),
            attenuation: (r(10) >> 8 & 0xFF) * 4,
            gains: pan_gains(r(9) >> 8, r(9)),
            lane: (r(8) as usize & 15, send_gain(r(8) >> 4)),
            cutoffs: (r(10) >> 5 & 1 == 0).then(|| [11, 12, 13, 14, 15].map(|i| r(i) & 0x1FFF)),
            // From -3 dB in steps of 0.75.
            resonance: 0xE00 + 0x80 * (r(10) & 31) as i32,
        }
    }

    /// The part of memory that it plays.
    pub fn bytes(&self) -> std::ops::Range<usize> {
        let size = match self.format {
            format::WIDE => 2 * (self.end + 1),
            format::BYTES => self.end + 1,
            _ => self.end / 2 + 1,
        };
        self.start as usize..(self.start + size) as usize
    }

    /// The sample after this one, or nothing at the end.
    fn next(&self, position: u32) -> Option<u32> {
        if position + 1 < self.end {
            Some(position + 1)
        } else {
            self.loops.then_some(self.loop_start)
        }
    }

    /// Whether nothing about the volume changes: then a sample takes a shorter way.
    fn is_steady(&self, voice: &Voice) -> bool {
        let is_level = match voice.phase {
            phase::SUSTAIN => self.volume_rates[2] < 2,
            _ => false,
        };
        is_level && self.pitch_wave.1 == 0 && self.volume_wave.1 == 0 && self.cutoffs.is_none()
    }
}

/// A lane of the effects, and how loud the sound is there.
pub struct Lane<'a> {
    pub samples: &'a mut [i32],
    pub gain: i32,
}

#[derive(Clone, Copy)]
struct Adpcm {
    signal: i32,
    step: i32,
}
state_fields!(Adpcm: signal, step);

impl Default for Adpcm {
    fn default() -> Self {
        Self::START
    }
}

impl Adpcm {
    const START: Self = Self {
        signal: 0,
        step: 127,
    };

    fn take(&mut self, sample: u8) -> i32 {
        let size = i32::from(sample & 7);
        let change = (self.step * (2 * size + 1)) >> 3;
        self.signal = if sample & 8 == 0 {
            (self.signal + change).min(0x7FFF)
        } else {
            (self.signal - change).max(-0x8000)
        };
        self.step = ((self.step * ADPCM_STEPS[size as usize]) >> 8).clamp(127, 24576);
        self.signal
    }
}

#[derive(Clone, Copy, Default)]
pub struct Voice {
    /// Its key is down. That stays so when a sound has come to its end: the key has to go up
    /// and down again before it plays once more.
    pub is_key_down: bool,
    pub is_on: bool,
    pub phase: u8,
    /// The attenuation, and a part of a step.
    pub level: u32,
    level_part: u32,
    /// Where the filter is.
    pub cutoff: u32,
    cutoff_part: u32,
    /// Which sample is `now`. The one after it is known, too.
    pub position: u32,
    fraction: u32,
    now: i32,
    next: i32,
    adpcm: Adpcm,
    adpcm_at_loop: Adpcm,
    /// It has come to its end since somebody looked.
    pub has_ended: bool,
    filter: [i32; 2],
    slow_time: u32,
    noise: u32,
}

impl StateItem for Voice {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.item(&mut self.is_key_down);
        codec.item(&mut self.is_on);
        codec.item(&mut self.phase);
        for number in [
            &mut self.level,
            &mut self.level_part,
            &mut self.cutoff,
            &mut self.cutoff_part,
            &mut self.position,
            &mut self.fraction,
            &mut self.slow_time,
            &mut self.noise,
        ] {
            codec.item(number);
        }
        codec.item(&mut self.now);
        codec.item(&mut self.next);
        codec.item(&mut self.adpcm);
        codec.item(&mut self.adpcm_at_loop);
        codec.item(&mut self.has_ended);
        codec.item(&mut self.filter);
        if codec.is_loading() {
            // Numbers that no chip has would overflow later.
            self.phase &= 3;
            self.level = self.level.min(SILENT);
            self.level_part &= 0x7FFF;
            self.cutoff &= 0x1FFF;
            self.cutoff_part &= 0x7FFF;
            self.position &= 0xFFFF;
            self.fraction &= 0x3FF;
            self.slow_time %= 1 << 18;
            let sample = |value: &mut i32| *value = i32::from(*value as i16);
            sample(&mut self.now);
            sample(&mut self.next);
            self.filter = self.filter.map(clamp_filter);
            for adpcm in [&mut self.adpcm, &mut self.adpcm_at_loop] {
                sample(&mut adpcm.signal);
                adpcm.step = adpcm.step.clamp(127, 24576);
            }
        }
    }
}

fn clamp_filter(value: i32) -> i32 {
    value.clamp(-0x2_0000, 0x1_FFFF)
}

/// A wave of the slow oscillator, 0 to 255.
fn wave(shape: u32, step: u32, noise: u32) -> u32 {
    match shape {
        0 => step,
        1 => {
            if step < 128 {
                0
            } else {
                255
            }
        }
        2 => {
            if step < 128 {
                2 * step
            } else {
                511 - 2 * step
            }
        }
        _ => noise & 255,
    }
}

impl Voice {
    pub fn begin(&mut self, settings: &Settings, ram: &SoundRam) {
        let is_instant = settings.volume_rates[0] >= 62;
        *self = Self {
            is_key_down: self.is_key_down,
            is_on: true,
            phase: phase::ATTACK,
            level: if is_instant { 0 } else { ATTACK_FROM },
            cutoff: settings.cutoffs.map_or(0x1FFF, |cutoffs| cutoffs[0]),
            slow_time: self.slow_time,
            noise: self.noise | 1,
            adpcm: Adpcm::START,
            adpcm_at_loop: Adpcm::START,
            ..Self::default()
        };
        self.now = self.fetch(settings, ram, 0);
        self.next = match settings.next(0) {
            Some(position) => self.fetch(settings, ram, position),
            None => 0,
        };
    }

    pub fn release(&mut self) {
        self.phase = phase::RELEASE;
    }

    pub fn restart_slow_wave(&mut self) {
        self.slow_time = 0;
    }

    /// Reads a sample. Those of ADPCM have to be read in order.
    fn fetch(&mut self, settings: &Settings, ram: &SoundRam, position: u32) -> i32 {
        let byte = |offset: u32| ram.0[(settings.start + offset) as usize & (SOUND_RAM - 1)];
        match settings.format {
            _ if settings.is_noise => {
                self.noise = self.noise >> 1 ^ (self.noise & 1).wrapping_neg() & 0x1_2000;
                i32::from(self.noise as u16 as i16)
            }
            format::WIDE => i32::from(i16::from_le_bytes([
                byte(2 * position),
                byte(2 * position + 1),
            ])),
            format::BYTES => i32::from(byte(position) as i8) << 8,
            _ => {
                if position == settings.loop_start {
                    if settings.format == format::ADPCM && self.has_wrapped(settings) {
                        self.adpcm = self.adpcm_at_loop;
                    } else {
                        self.adpcm_at_loop = self.adpcm;
                    }
                }
                self.adpcm
                    .take(byte(position / 2) >> (4 * (position & 1)) & 15)
            }
        }
    }

    /// Whether the sample after `position` is the first of the loop.
    fn has_wrapped(&self, settings: &Settings) -> bool {
        self.position + 1 >= settings.end
    }

    /// Goes to the next sample. False if there is none.
    fn advance(&mut self, settings: &Settings, ram: &SoundRam) -> bool {
        let Some(position) = settings.next(self.position) else {
            self.has_ended = true;
            self.is_on = false;
            return false;
        };
        if position <= self.position {
            self.has_ended = true;
        }
        self.position = position;
        self.now = self.next;
        self.next = match settings.next(position) {
            Some(position) => self.fetch(settings, ram, position),
            None => 0,
        };
        true
    }

    /// Adds its sound to the samples, and to a lane of the effects.
    pub fn play(
        &mut self,
        settings: &Settings,
        ram: &SoundRam,
        out: &mut [[i32; 2]],
        lane: Option<Lane<'_>>,
    ) {
        match lane {
            Some(lane) => self.play_into(settings, ram, out, lane, true),
            None => {
                let (samples, gain) = (&mut [][..], 0);
                self.play_into(settings, ram, out, Lane { samples, gain }, false);
            }
        }
    }

    #[inline(always)]
    fn play_into(
        &mut self,
        settings: &Settings,
        ram: &SoundRam,
        out: &mut [[i32; 2]],
        lane: Lane<'_>,
        has_lane: bool,
    ) {
        // The effects get four more bits.
        let give = |samples: &mut [i32], at: usize, sample: i32, level: i32| {
            if has_lane {
                let sample = i64::from((sample * level) >> 12);
                samples[at] += ((sample * i64::from(lane.gain)) >> 16) as i32;
            }
        };
        if settings.is_steady(self) {
            let level = gain(settings.attenuation + self.level);
            let mut count = 0;
            for (at, [left, right]) in out.iter_mut().enumerate() {
                let sample = self.sample();
                give(lane.samples, at, sample, level);
                let sample = (sample * level) >> 16;
                *left += (sample * settings.gains[0]) >> 16;
                *right += (sample * settings.gains[1]) >> 16;
                count += 1;
                if !self.move_on(settings, ram, settings.pitch) {
                    break;
                }
            }
            // As on the longer way: nobody may see which one it took.
            self.slow_time = (self.slow_time + count) % (settings.slow_step << 8);
            return;
        }
        for (at, [left, right]) in out.iter_mut().enumerate() {
            let step = (self.slow_time / settings.slow_step) & 255;
            let mut attenuation = settings.attenuation + self.level;
            if let (shape, depth @ 1..) = settings.volume_wave {
                attenuation += wave(shape, step, self.noise) >> (7 - depth);
            }
            let mut sample = self.sample();
            if settings.cutoffs.is_some() {
                sample = self.pass_filter(sample, settings.resonance);
            }
            let level = gain(attenuation);
            give(lane.samples, at, sample, level);
            let sample = (sample * level) >> 16;
            *left += (sample * settings.gains[0]) >> 16;
            *right += (sample * settings.gains[1]) >> 16;

            let mut pitch = settings.pitch;
            if let (shape, depth @ 1..) = settings.pitch_wave {
                // The other shapes begin in the middle.
                let step = if shape == 1 {
                    step
                } else {
                    (step + 64 * (shape / 2)) & 255
                };
                let bend = wave(shape, step, self.noise) as i32 - 128;
                let bend = (i64::from(pitch) * i64::from(bend)) >> (16 - depth);
                pitch = (i64::from(pitch) + bend) as u32;
            }
            self.slow_time = (self.slow_time + 1) % (settings.slow_step << 8);
            self.move_envelopes(settings);
            if !self.is_on || !self.move_on(settings, ram, pitch) {
                self.is_on = false;
                return;
            }
        }
    }

    #[inline(always)]
    fn sample(&self) -> i32 {
        self.now + (((self.next - self.now) * self.fraction as i32) >> 10)
    }

    #[inline(always)]
    fn move_on(&mut self, settings: &Settings, ram: &SoundRam, pitch: u32) -> bool {
        self.fraction += pitch;
        while self.fraction >= 1024 {
            self.fraction -= 1024;
            if !self.advance(settings, ram) {
                // What is left is less than a sample, as a state expects.
                self.fraction &= 1023;
                return false;
            }
        }
        true
    }

    fn pass_filter(&mut self, sample: i32, resonance: i32) -> i32 {
        // Five bits of exponent, eight of a fraction.
        let factor = ((self.cutoff & 0xFF | 0x100) << 4 >> (self.cutoff >> 8 ^ 31)) as i32;
        let [last, before] = self.filter;
        let sum = i64::from(factor) * i64::from(sample)
            + i64::from(0x2000 - factor + resonance) * i64::from(last)
            - i64::from(resonance) * i64::from(before);
        let result = clamp_filter((sum >> 13) as i32);
        self.filter = [result, last];
        result.clamp(-0x8000, 0x7FFF)
    }

    fn move_envelopes(&mut self, settings: &Settings) {
        let phase = usize::from(self.phase);
        self.level_part += speed(settings.volume_rates[phase]);
        let steps = self.level_part >> 15;
        self.level_part &= 0x7FFF;
        if self.phase == phase::ATTACK {
            for _ in 0..steps {
                self.level = self.level.saturating_sub((self.level >> 4) + 1);
            }
        } else {
            self.level = (self.level + steps).min(SILENT);
        }
        if let Some(cutoffs) = settings.cutoffs {
            self.cutoff_part += speed(settings.filter_rates[phase]) * 2;
            let steps = self.cutoff_part >> 15;
            self.cutoff_part &= 0x7FFF;
            let target = cutoffs[phase + 1];
            self.cutoff = if self.cutoff < target {
                (self.cutoff + steps).min(target)
            } else {
                self.cutoff.saturating_sub(steps).max(target)
            };
        }
        match self.phase {
            phase::ATTACK => {
                let is_over = if settings.follows_loop {
                    self.position >= settings.loop_start
                } else {
                    self.level == 0
                };
                if is_over {
                    self.phase = phase::DECAY;
                }
            }
            phase::DECAY if self.level >> 5 >= settings.decay_level => {
                self.phase = phase::SUSTAIN;
            }
            phase::RELEASE if self.level >= SILENT => self.is_on = false,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Times in milliseconds from 8 to 0x1FF8, from the manual's table 8-14. The chip's own
    /// steps are a bit coarser.
    #[test]
    fn the_filter_moves_as_fast_as_the_manual_says() {
        for (rate, time) in [(20, 680.0), (24, 172.0), (28, 44.0), (30, 22.0), (31, 14.0)] {
            let mut registers = [0; 18];
            registers[4] = 0x1F;
            registers[5] = 15 << 10;
            registers[11] = 8;
            registers[12..16].fill(0x1FF8);
            registers[16] = rate << 8;
            registers[17] = rate << 8 | rate;
            let settings = Settings::new(&registers);
            let mut voice = Voice {
                cutoff: 8,
                ..Voice::default()
            };
            let mut samples = 0;
            while voice.cutoff < 0x1FF8 {
                voice.move_envelopes(&settings);
                samples += 1;
            }
            let took = f64::from(samples) / 44.1;
            assert!((took / time - 1.0).abs() < 0.12, "{rate}: {took} ms");
        }
    }
}
