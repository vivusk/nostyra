//! One of the 32 voices of the mixer: compressed samples or plain ones, and how loud they are.
//! The compression and the rates of the envelope are those of the PlayStation's sound chip
//! (psx-spx, "SPU ADPCM Samples" and "SPU Volume and ADSR Generator"). What is different here
//! was measured with programs of our own on PPSSPP.

use nostyra_core_kit::state_fields;

/// The highest level of the envelope.
pub const HIGHEST: u32 = 0x4000_0000;
/// The volume, and the pitch, at which samples stay as they are.
pub const ONE: u32 = 0x1000;
/// Samples in a compressed block, and its bytes.
const BLOCK: usize = 28;
const BLOCK_SIZE: u32 = 16;
/// Silence before a voice begins, in samples.
const START: u32 = 32;
/// Where a level rises more slowly from there on.
const BEND: u32 = 0x3000_0000;

/// What a voice plays.
pub mod source {
    pub const NOTHING: u8 = 0;
    pub const COMPRESSED: u8 = 1;
    pub const PLAIN: u8 = 2;
}

pub mod phase {
    pub const ATTACK: u8 = 0;
    pub const DECAY: u8 = 1;
    pub const SUSTAIN: u8 = 2;
    pub const RELEASE: u8 = 3;
    pub const OFF: u8 = 4;
}

/// How a level changes, as in `PspSasADSRCurveModes`.
pub mod curve {
    pub const UP: u8 = 0;
    pub const DOWN: u8 = 1;
    pub const BENT: u8 = 2;
    /// By a part of itself.
    pub const FADE: u8 = 3;
    /// By a part of what is missing.
    pub const FILL: u8 = 4;
    pub const DIRECT: u8 = 5;
}

/// Of a compressed block. PPSSPP plays a block with a 1, which ends a voice in psx-spx, and what
/// is behind it like any other.
mod flag {
    pub const REPEAT: u8 = 3;
    pub const START: u8 = 6;
    pub const END: u8 = 7;
}

#[derive(Clone, Copy)]
pub struct Voice {
    pub source: u8,
    /// Where the samples are, and how many bytes (or samples, if they are plain).
    pub address: u32,
    pub size: u32,
    /// Where plain samples go on at the end: behind it if they do not. Compressed ones say
    /// so themselves, if this is 0.
    pub repeat: u32,
    pub pitch: u32,
    /// To the left and to the right, and what is sent to the reverb.
    pub volume: [i32; 4],
    /// For the four phases.
    pub curves: [u8; 4],
    pub rates: [u32; 4],
    /// Where the decay ends.
    pub sustain: u32,
    pub is_paused: bool,
    phase: u8,
    height: u32,
    wait: u32,
    /// Where the next samples come from, and where compressed ones go on.
    at: u32,
    start: u32,
    block: [i16; BLOCK],
    used: u8,
    /// The samples around the current place, and the part of the way between them.
    now: i16,
    next: i16,
    part: u32,
    is_over: bool,
}

state_fields!(Voice: source, address, size, repeat, pitch, volume, curves, rates, sustain, is_paused,
    phase, height, wait, at, start, block, used, now, next, part, is_over);

impl Default for Voice {
    fn default() -> Self {
        Self {
            source: source::NOTHING,
            address: 0,
            size: 0,
            repeat: 0,
            pitch: ONE,
            volume: [ONE as i32; 4],
            curves: [curve::UP, curve::DOWN, curve::UP, curve::DOWN],
            rates: [0; 4],
            sustain: 0,
            is_paused: false,
            phase: phase::OFF,
            height: 0,
            wait: 0,
            at: 0,
            start: 0,
            block: [0; BLOCK],
            used: BLOCK as u8,
            now: 0,
            next: 0,
            part: 0,
            is_over: false,
        }
    }
}

/// Reads bytes of the program's memory.
pub trait Read: Fn(u32, &mut [u8]) {}
impl<T: Fn(u32, &mut [u8])> Read for T {}

impl Voice {
    pub fn is_off(&self) -> bool {
        self.phase == phase::OFF
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// False if it plays already or is paused.
    pub fn key_on(&mut self, read: &impl Read) -> bool {
        if self.phase < phase::RELEASE || self.is_paused {
            return false;
        }
        (self.phase, self.height, self.wait) = (phase::ATTACK, 0, START);
        (self.at, self.start, self.part) = (0, 0, 0);
        (self.block, self.used, self.is_over) = ([0; BLOCK], BLOCK as u8, false);
        // Compressed samples come one later than plain ones.
        if self.source != source::COMPRESSED {
            self.now = self.take(read);
        } else {
            self.now = 0;
        }
        self.next = self.take(read);
        true
    }

    /// False if it does not play, or not any more.
    pub fn key_off(&mut self) -> bool {
        let plays = self.phase < phase::RELEASE && !self.is_paused;
        if plays {
            self.phase = phase::RELEASE;
        }
        plays
    }

    /// Takes the whole envelope from two numbers, in the way of the PlayStation's registers.
    /// The heights that `__sceSasGetEnvelopeHeight` gives on PPSSPP differ from what psx-spx
    /// says in two ways: steps are 7 to 4 instead of 8 to 5 in every direction (a rate of 0x28
    /// rises by 0x70000 each sample, 0x2B by 0x40000), and where the level fades while a voice
    /// is held it goes four times as slowly (by 2^-15.19 of itself at 0x28, 2^-16 at 0x2B).
    pub fn set_envelope(&mut self, [first, second]: [u32; 2]) {
        // Seven bits: a shift, and two for the step.
        let rate = |bits: u32| {
            let rate = (7 - (bits & 3)) << 26 >> (bits >> 2 & 31);
            if bits & 0x7F == 0x7F {
                0
            } else {
                rate.max(1)
            }
        };
        let shifted = |most: u32, shift: u32| if shift == 31 { 0 } else { most >> shift };
        let is_set = |value: u32, bit: u32| value >> bit & 1 != 0;
        let held = rate(second >> 6);
        let (sustain, held) = match (is_set(second, 15), is_set(second, 14)) {
            (false, false) => (curve::UP, held),
            (false, true) => (curve::DOWN, held),
            (true, false) => (curve::BENT, held),
            (true, true) => (curve::FADE, held / 4),
        };
        let release = second & 31;
        self.curves = [
            if is_set(first, 15) {
                curve::BENT
            } else {
                curve::UP
            },
            curve::FADE,
            sustain,
            if is_set(second, 5) {
                curve::FADE
            } else {
                curve::DOWN
            },
        ];
        self.rates = [
            rate(first >> 8),
            0x8000_0000 >> (first >> 4 & 15),
            held,
            if is_set(second, 5) {
                shifted(0x8000_0000, release)
            } else {
                shifted(0x1000_0000, release)
            },
        ];
        self.sustain = ((first & 15) + 1) << 26;
    }

    /// The next sample. The voice is over with a 0 after the last one.
    fn take(&mut self, read: &impl Read) -> i16 {
        if usize::from(self.used) >= BLOCK && !self.fill(read) {
            self.is_over = true;
            return 0;
        }
        let sample = self.block[usize::from(self.used)];
        self.used += 1;
        sample
    }

    /// Gets the next samples from memory. False if there are none.
    fn fill(&mut self, read: &impl Read) -> bool {
        match self.source {
            source::COMPRESSED => {
                let mut bytes = [0; BLOCK_SIZE as usize];
                if self.at.saturating_add(BLOCK_SIZE) > self.size {
                    return false;
                }
                read(self.address.wrapping_add(self.at), &mut bytes);
                let flags = bytes[1];
                if flags == flag::END {
                    return false;
                }
                if flags == flag::START {
                    self.start = self.at;
                }
                self.unpack(&bytes);
                self.used = 0;
                self.at = if self.repeat == 0 && flags == flag::REPEAT {
                    self.start
                } else {
                    self.at + BLOCK_SIZE
                };
                true
            }
            source::PLAIN => {
                if self.at >= self.size {
                    self.at = self.repeat;
                }
                let count = self.size.saturating_sub(self.at).min(BLOCK as u32) as usize;
                if count == 0 {
                    return false;
                }
                let mut bytes = [0; 2 * BLOCK];
                let from = self.address.wrapping_add(self.at.wrapping_mul(2));
                read(from, &mut bytes[..2 * count]);
                // They are at the end of the block if there are fewer.
                let samples = &mut self.block[BLOCK - count..];
                for (sample, bytes) in samples.iter_mut().zip(bytes.as_chunks().0) {
                    *sample = i16::from_le_bytes(*bytes);
                }
                self.used = (BLOCK - count) as u8;
                self.at += count as u32;
                true
            }
            _ => false,
        }
    }

    fn unpack(&mut self, bytes: &[u8; BLOCK_SIZE as usize]) {
        let shift = u32::from(bytes[0] & 15);
        let (new, old) = match bytes[0] >> 4 {
            1 => (60, 0),
            2 => (115, -52),
            3 => (98, -55),
            4 => (122, -60),
            _ => (0, 0),
        };
        let mut older = i32::from(self.block[BLOCK - 2]);
        let mut last = i32::from(self.block[BLOCK - 1]);
        for (i, sample) in self.block.iter_mut().enumerate() {
            let bits = u16::from(bytes[2 + i / 2]) >> (4 * (i % 2)) << 12;
            let value = (i32::from(bits as i16) >> shift) + ((last * new + older * old) >> 6);
            older = last;
            last = value.clamp(-0x8000, 0x7FFF);
            *sample = last as i16;
        }
    }

    /// Adds the next samples to those of other voices, before and behind the reverb.
    pub fn play(&mut self, dry: &mut [[i32; 2]], sent: &mut [[i32; 2]], read: &impl Read) {
        if self.is_off() || self.is_paused {
            return;
        }
        let wait = dry.len().min(self.wait as usize);
        self.wait -= wait as u32;
        for (dry, sent) in dry.iter_mut().zip(sent).skip(wait) {
            let (now, next) = (i32::from(self.now), i32::from(self.next));
            let sample = now + (((next - now) * self.part as i32) >> 12);
            // The level with 15 bits, to the nearest.
            let sample = (sample * ((self.height + 0x4000) >> 15) as i32) >> 15;
            let [left, right, send_left, send_right] = self.volume.map(|v| (sample * v) >> 12);
            dry[0] += left;
            dry[1] += right;
            sent[0] += send_left;
            sent[1] += send_right;
            self.change_level();
            self.part += self.pitch;
            while self.part >= ONE {
                self.part -= ONE;
                if self.is_over {
                    self.phase = phase::OFF;
                }
                self.now = self.next;
                self.next = if self.is_over { 0 } else { self.take(read) };
            }
            if self.is_off() {
                self.height = 0;
                return;
            }
        }
    }

    /// One step of the envelope.
    fn change_level(&mut self) {
        let phase = usize::from(self.phase) % 4;
        let (rate, height) = (i64::from(self.rates[phase]), i64::from(self.height));
        let part = |of: i64| (of * rate) >> 32;
        let new = match self.curves[phase] {
            curve::UP => height + rate,
            curve::DOWN => height - rate,
            curve::BENT if self.height < BEND => height + rate,
            curve::BENT => height + rate / 4,
            curve::FADE => height + part(-height),
            // On PPSSPP it rises on when hardly anything is missing.
            curve::FILL => height + part(i64::from(HIGHEST) - height) + 0x4000,
            _ => rate,
        };
        self.height = new.clamp(0, HIGHEST.into()) as u32;
        match self.phase {
            phase::ATTACK if self.height == HIGHEST => self.phase = phase::DECAY,
            phase::DECAY if self.height <= self.sustain => self.phase = phase::SUSTAIN,
            phase::SUSTAIN | phase::RELEASE if self.height == 0 => self.phase = phase::OFF,
            _ => {}
        }
    }

    /// Brings values of a damaged state back into reach.
    pub fn repair(&mut self) {
        let most = ONE as i32;
        self.pitch = self.pitch.min(4 * ONE);
        self.volume = self.volume.map(|volume| volume.clamp(-most, most));
        self.rates = self.rates.map(|rate| rate.min(0x8000_0000));
        self.height = self.height.min(HIGHEST);
        self.phase = self.phase.min(phase::OFF);
        self.part %= ONE;
        self.at = self.at.min(self.size);
    }
}
