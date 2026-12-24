//! One S-DSP voice: BRR decoding, interpolation and envelope.

use crate::dsp::samples_to_step;
use crate::dsp_tables::RATE_PERIODS;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(u8)]
pub enum Phase {
    #[default]
    Release,
    Attack,
    Decay,
    Sustain,
}

const ENVELOPE_MAX: i32 = 0x7FF;
/// Samples of silence between a key-on and the first sound.
const KEY_ON_DELAY: u8 = 5;
const BLOCK_BYTES: u16 = 9;
/// Interpolation position of one block: 16 samples of 4096 steps.
const BLOCK_SPAN: u32 = 16 << 12;

/// Samples in the longest batch.
pub const BATCH: usize = 64;
/// What a released voice's envelope loses with every sample.
const RELEASE_STEP: i32 = 8;

/// Register values that stay fixed for a batch.
pub struct VoiceSetup {
    pub volume: [i32; 2],
    pub pitch: u16,
    pub directory_entry: u16,
    pub adsr: [u8; 2],
    pub gain: u8,
    pub modulated: bool,
    pub feeds_modulation: bool,
    pub noise: bool,
    /// Whether the voice's samples go to the output and to the echo.
    pub heard: bool,
    pub echo: bool,
    pub counter: u16,
}

#[derive(Clone, Default)]
pub struct Voice {
    pub phase: Phase,
    pub envelope: i32,
    pub key_on_delay: u8,
    /// Position in the decoded block, 12 fractional bits.
    pub position: u32,
    /// Address of the current BRR block and its header.
    pub block: u16,
    pub header: u8,
    /// Three samples of the previous block, then the current 16.
    pub samples: [i16; 19],
    pub last_output: i32,
    /// Clears the voice's end flag.
    pub just_started: bool,
}

/// How the envelope moves in one step.
#[derive(Clone, Copy)]
enum Motion {
    Hold,
    Add(i32),
    Exponential,
    Bent,
}

fn word(ram: &[u8; 0x1_0000], at: u16) -> u16 {
    u16::from_le_bytes([ram[usize::from(at)], ram[usize::from(at.wrapping_add(1))]])
}

/// Adds a voice to a stereo buffer, which saturates after every voice.
#[inline(always)]
fn mix(samples: &[i32], volume: [i32; 2], buffer: &mut [[i32; 2]]) {
    for (sample, frame) in samples.iter().zip(buffer) {
        for side in 0..2 {
            let level = (sample * volume[side]) >> 7;
            frame[side] = (frame[side] + level).clamp(-0x8000, 0x7FFF);
        }
    }
}

impl Voice {
    pub fn key_on(&mut self) {
        self.key_on_delay = KEY_ON_DELAY;
        self.phase = Phase::Attack;
        self.envelope = 0;
        self.just_started = true;
    }

    pub fn key_off(&mut self) {
        self.phase = Phase::Release;
    }

    pub fn silence(&mut self) {
        self.phase = Phase::Release;
        self.envelope = 0;
    }

    pub fn envelope_register(&self) -> u8 {
        (self.envelope >> 4) as u8
    }

    pub fn output_register(&self) -> u8 {
        (self.last_output >> 8) as u8
    }

    /// Runs the voice for a batch of `heard.len()` samples, adding them to `heard` and
    /// `echo` as far as the setup asks for it. Returns whether it met an end block.
    pub fn run(
        &mut self,
        setup: &VoiceSetup,
        ram: &[u8; 0x1_0000],
        kernel: &[[i16; 4]; 256],
        noise: &[i32],
        previous: &mut [i32],
        [heard, echo]: [&mut [[i32; 2]]; 2],
    ) -> bool {
        let count = noise.len();
        let mut at = 0;
        let mut ended = false;
        while self.key_on_delay > 0 && at < count {
            self.key_on_delay -= 1;
            previous[at] = 0;
            self.last_output = 0;
            at += 1;
            if self.key_on_delay == 0 {
                self.start_sample(setup, ram, &mut ended);
            }
        }
        if at == count {
            return ended;
        }
        if self.envelope == 0 && self.phase == Phase::Release && !setup.modulated {
            // Silent until the next key-on: only the block position still matters.
            self.position += u32::from(setup.pitch) * (count - at) as u32;
            while self.position >= BLOCK_SPAN {
                self.position -= BLOCK_SPAN;
                self.next_block(setup, ram, &mut ended);
            }
            previous[at..].fill(0);
            self.last_output = 0;
            return ended;
        }
        let used = setup.heard || setup.echo || setup.feeds_modulation;
        let (mut motion, mut rate) = self.motion(setup);
        let mut wait = samples_to_step(setup.counter_at(at), rate);
        // From one change of the envelope, the block or the pitch to the next.
        while at < count {
            let pitch = self.pitch(setup, previous[at]);
            let mut length = if setup.modulated { 1 } else { count - at };
            if pitch > 0 {
                length = length.min((BLOCK_SPAN - self.position).div_ceil(pitch) as usize);
            }
            if self.phase != Phase::Release {
                length = length.min((wait as usize).saturating_add(1));
            }
            let end = at + length;
            if used {
                let mut samples = [0i32; BATCH];
                let samples = &mut samples[..length];
                if setup.noise {
                    samples.copy_from_slice(&noise[at..end]);
                } else {
                    self.interpolate(kernel, pitch, samples);
                }
                self.apply_envelope(samples);
                self.last_output = samples[length - 1];
                if setup.feeds_modulation {
                    previous[at..end].copy_from_slice(samples);
                }
                if setup.heard {
                    mix(samples, setup.volume, &mut heard[at..end]);
                }
                if setup.echo {
                    mix(samples, setup.volume, &mut echo[at..end]);
                }
            } else if end == count {
                // Only the last sample is left in a register.
                let mut last = [noise[end - 1]];
                let before = length as u32 - 1;
                let (position, envelope) = (self.position, self.envelope);
                self.position += pitch * before;
                if !setup.noise {
                    self.interpolate(kernel, pitch, &mut last);
                }
                if self.phase == Phase::Release {
                    self.envelope = (envelope - RELEASE_STEP * before as i32).max(0);
                }
                self.apply_envelope(&mut last);
                (self.position, self.envelope) = (position, envelope);
                self.last_output = last[0];
            }
            at = end;
            // Envelope, for the next sample.
            if self.phase == Phase::Release {
                self.envelope = (self.envelope - RELEASE_STEP * length as i32).max(0);
            } else if wait as usize == length - 1 {
                self.step_envelope(motion, setup);
                (motion, rate) = self.motion(setup);
                wait = samples_to_step(setup.counter_at(end), rate);
            } else {
                wait -= length as u32;
            }
            self.position += pitch * length as u32;
            if self.position >= BLOCK_SPAN {
                self.position -= BLOCK_SPAN;
                self.next_block(setup, ram, &mut ended);
                self.decode_block(ram);
            }
        }
        ended
    }

    /// Interpolation steps per sample; `modulation` is the previous voice's output.
    #[inline(always)]
    fn pitch(&self, setup: &VoiceSetup, modulation: i32) -> u32 {
        let mut pitch = i32::from(setup.pitch);
        if setup.modulated {
            pitch += ((modulation >> 5) * pitch) >> 10;
        }
        pitch.clamp(0, 0x7FFF) as u32
    }

    /// Scales the samples; only a release changes the envelope from one to the next.
    #[inline(always)]
    fn apply_envelope(&self, samples: &mut [i32]) {
        if self.phase == Phase::Release {
            for (sample, step) in samples.iter_mut().zip(0i32..) {
                let envelope = (self.envelope - RELEASE_STEP * step).max(0);
                *sample = ((*sample * envelope) >> 11) & !1;
            }
        } else {
            for sample in samples {
                *sample = ((*sample * self.envelope) >> 11) & !1;
            }
        }
    }

    fn start_sample(&mut self, setup: &VoiceSetup, ram: &[u8; 0x1_0000], ended: &mut bool) {
        self.block = word(ram, setup.directory_entry);
        self.samples = [0; 19];
        self.position = 0;
        self.enter_block(ram, ended);
        self.decode_block(ram);
    }

    /// Follows the end / loop flags of the block just finished.
    fn next_block(&mut self, setup: &VoiceSetup, ram: &[u8; 0x1_0000], ended: &mut bool) {
        self.block = if self.header & 1 != 0 {
            word(ram, setup.directory_entry.wrapping_add(2))
        } else {
            self.block.wrapping_add(BLOCK_BYTES)
        };
        self.enter_block(ram, ended);
    }

    fn enter_block(&mut self, ram: &[u8; 0x1_0000], ended: &mut bool) {
        self.header = ram[usize::from(self.block)];
        if self.header & 1 != 0 {
            *ended = true;
            if self.header & 2 == 0 {
                // An end block without loop cuts the voice off at once.
                self.silence();
            }
        }
    }

    fn decode_block(&mut self, ram: &[u8; 0x1_0000]) {
        self.samples.copy_within(16.., 0);
        match self.header >> 2 & 3 {
            0 => self.decode_samples(ram, |_, _| 0),
            1 => self.decode_samples(ram, |p1, _| (p1 >> 1) + (-p1 >> 5)),
            2 => self.decode_samples(ram, |p1, p2| p1 - p2 + (p2 >> 4) + ((p1 * -3) >> 6)),
            _ => self.decode_samples(ram, |p1, p2| p1 - p2 + ((p1 * -13) >> 7) + ((p2 * 3) >> 4)),
        }
    }

    /// Decodes the block's nibbles; `predict` makes a guess from the two samples before.
    #[inline(always)]
    fn decode_samples(&mut self, ram: &[u8; 0x1_0000], predict: impl Fn(i32, i32) -> i32) {
        let shift = self.header >> 4;
        let mut older = i32::from(self.samples[1]);
        let mut old = i32::from(self.samples[2]);
        let (pairs, _) = self.samples[3..].as_chunks_mut::<2>();
        for (index, pair) in pairs.iter_mut().enumerate() {
            let byte = ram[usize::from(self.block.wrapping_add(1 + index as u16))];
            let nibbles = [byte as i8 >> 4, (byte << 4) as i8 >> 4];
            for (stored, nibble) in pair.iter_mut().zip(nibbles) {
                let sample = if shift <= 12 {
                    (i32::from(nibble) << shift) >> 1
                } else {
                    i32::from(nibble >> 3) << 11
                };
                // Samples are kept at half scale ×2, as the hardware's 15-bit storage does.
                let sample = sample + predict(old, older >> 1);
                *stored = (sample.clamp(-0x8000, 0x7FFF) * 2) as i16;
                older = old;
                old = i32::from(*stored);
            }
        }
    }

    #[inline(always)]
    fn interpolate(&self, kernel: &[[i16; 4]; 256], pitch: u32, output: &mut [i32]) {
        let mut position = self.position;
        for sample in output {
            let first = (position >> 12) as usize & 0xF;
            let taps = &kernel[(position >> 4) as usize & 0xFF];
            let samples = &self.samples[first..first + 4];
            let product = |i: usize| (i32::from(taps[i]) * i32::from(samples[i])) >> 11;
            // The first three taps wrap, the last one saturates.
            let sum = i32::from((product(0) + product(1) + product(2)) as i16) + product(3);
            *sample = sum.clamp(-0x8000, 0x7FFF) & !1;
            position += pitch;
        }
    }

    fn motion(&self, setup: &VoiceSetup) -> (Motion, usize) {
        let [adsr1, adsr2] = setup.adsr;
        if adsr1 & 0x80 != 0 {
            return match self.phase {
                Phase::Release => (Motion::Hold, 0),
                Phase::Attack => {
                    let rate = usize::from(adsr1 & 0xF) * 2 + 1;
                    (Motion::Add(if rate == 31 { 0x400 } else { 0x20 }), rate)
                }
                Phase::Decay => (Motion::Exponential, usize::from(adsr1 >> 3 & 0xE) + 0x10),
                Phase::Sustain => (Motion::Exponential, usize::from(adsr2 & 0x1F)),
            };
        }
        let rate = usize::from(setup.gain & 0x1F);
        match setup.gain >> 5 {
            4 => (Motion::Add(-0x20), rate),
            5 => (Motion::Exponential, rate),
            6 => (Motion::Add(0x20), rate),
            7 => (Motion::Bent, rate),
            // Direct gain applies on every sample.
            _ => (Motion::Hold, 31),
        }
    }

    fn step_envelope(&mut self, motion: Motion, setup: &VoiceSetup) {
        let level = self.envelope;
        let next = match motion {
            Motion::Hold => i32::from(setup.gain & 0x7F) << 4,
            Motion::Add(step) => level + step,
            Motion::Exponential => level - ((level - 1) >> 8) - 1,
            Motion::Bent => level + if level < 0x600 { 0x20 } else { 8 },
        };
        let sustain_level = if setup.adsr[0] & 0x80 != 0 {
            setup.adsr[1]
        } else {
            setup.gain
        } >> 5;
        if self.phase == Phase::Decay && next >> 8 == i32::from(sustain_level) {
            self.phase = Phase::Sustain;
        }
        if self.phase == Phase::Attack && next >= 0x7E0 {
            self.phase = Phase::Decay;
        }
        self.envelope = next.clamp(0, ENVELOPE_MAX);
    }
}

impl VoiceSetup {
    /// Shared counter value `samples` into the batch.
    fn counter_at(&self, samples: usize) -> u16 {
        let range = i32::from(crate::dsp_tables::COUNTER_RANGE);
        (i32::from(self.counter) - samples as i32).rem_euclid(range) as u16
    }
}

const _: () = assert!(
    RATE_PERIODS[31] == 1,
    "direct gain relies on rate 31 stepping always"
);
