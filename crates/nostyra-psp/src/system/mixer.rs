//! The mixer with 32 voices, which is a library (`sceSasCore`).

use nostyra_core_kit::{StateCodec, StateItem};

use crate::console::Console;
use crate::reverb::{Reverb, NONE};
use crate::voice::{curve, source, Voice, HIGHEST, ONE};

// As in `PspSasErrorCodes`, and what PPSSPP says to a wrong start.
const BAD_GRAIN: u32 = 0x8042_0001;
const BAD_COUNT: u32 = 0x8042_0002;
const BAD_MODE: u32 = 0x8042_0003;
const BAD_RATE: u32 = 0x8042_0004;
const BAD_ADDRESS: u32 = 0x8042_0005;
const BAD_VOICE: u32 = 0x8042_0010;
const BAD_NOISE: u32 = 0x8042_0011;
const BAD_PITCH: u32 = 0x8042_0012;
const BAD_CURVE: u32 = 0x8042_0013;
const BAD_SIZE: u32 = 0x8042_0014;
const BAD_REPEAT: u32 = 0x8042_0015;
const BAD_STATE: u32 = 0x8042_0016;
const BAD_VOLUME: u32 = 0x8042_0018;
const BAD_SPEED: u32 = 0x8042_0019;
const BAD_COUNT_OF_SAMPLES: u32 = 0x8042_001A;
const BAD_EFFECT: u32 = 0x8042_0020;
const BAD_FEEDBACK: u32 = 0x8042_0021;
const BAD_DELAY: u32 = 0x8042_0022;
const BAD_EFFECT_VOLUME: u32 = 0x8042_0023;

const VOICES: usize = 32;
const LONGEST: u32 = 2048;

pub struct Mixer {
    /// Samples of a call.
    grain: u32,
    /// Whether the four sums come one after the other.
    is_split: bool,
    voices: [Voice; VOICES],
    /// The voices that do not play, as of the last call.
    ended: u32,
    reverb: Reverb,
    /// Whether voices are heard without the reverb, and with it.
    is_dry: bool,
    is_wet: bool,
    volume: [i32; 2],
}

impl StateItem for Mixer {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("grain", &mut self.grain);
        codec.field("is_split", &mut self.is_split);
        codec.field("voices", &mut self.voices);
        codec.field("ended", &mut self.ended);
        codec.field("reverb", &mut self.reverb);
        codec.field("is_dry", &mut self.is_dry);
        codec.field("is_wet", &mut self.is_wet);
        codec.field("volume", &mut self.volume);
        if codec.is_loading() {
            self.grain = self.grain.min(LONGEST);
            self.volume = self.volume.map(|volume| volume.clamp(0, ONE as i32));
            self.voices.iter_mut().for_each(Voice::repair);
        }
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Self {
            grain: 256,
            is_split: false,
            voices: [Voice::default(); VOICES],
            ended: u32::MAX,
            reverb: Reverb::default(),
            is_dry: true,
            is_wet: false,
            volume: [0; 2],
        }
    }
}

fn is_grain(grain: u32) -> bool {
    (64..=LONGEST).contains(&grain) && grain.is_multiple_of(32)
}

impl Mixer {
    /// Everything that plays for so many samples: with the reverb, or the four sums.
    fn run(&mut self, read: &impl Fn(u32, &mut [u8])) -> [Vec<[i32; 2]>; 2] {
        let mut dry = vec![[0; 2]; self.grain as usize];
        let mut sent = dry.clone();
        for (i, voice) in self.voices.iter_mut().enumerate() {
            voice.play(&mut dry, &mut sent, read);
            self.ended = self.ended & !(1 << i) | u32::from(voice.is_off()) << i;
        }
        if !self.is_split {
            if !self.is_dry {
                dry.fill([0; 2]);
            }
            self.reverb.run(&mut sent);
            if self.is_wet {
                for (dry, sent) in dry.iter_mut().zip(&sent) {
                    for side in 0..2 {
                        dry[side] += (sent[side] * self.volume[side]) >> 12;
                    }
                }
            }
        }
        [dry, sent]
    }
}

impl Console {
    /// The voice with the number in the second argument.
    fn voice(&mut self) -> Option<&mut Voice> {
        let number = self.a(1) as usize;
        self.kernel.mixer.voices.get_mut(number)
    }

    /// Mixes the next samples, and adds what is there already at this volume.
    fn mix(&mut self, there: Option<[i32; 2]>) -> u32 {
        let to = self.a(1);
        if to == 0 {
            return BAD_SIZE;
        }
        let mut mixer = std::mem::take(&mut self.kernel.mixer);
        let [mut dry, sent] = mixer.run(&|at, bytes| self.copy_bytes(at, bytes));
        let is_split = mixer.is_split;
        self.kernel.mixer = mixer;
        let size = 4 * dry.len() * if is_split { 2 } else { 1 };
        if let (Some(volume), false) = (there, is_split) {
            let old = self.read_bytes(to, size);
            for (sum, old) in dry.iter_mut().zip(old.as_chunks::<4>().0) {
                let old = [[old[0], old[1]], [old[2], old[3]]].map(i16::from_le_bytes);
                for side in 0..2 {
                    sum[side] += (i32::from(old[side]) * volume[side]) >> 12;
                }
            }
        }
        let bytes = |sample: i32| (sample.clamp(-0x8000, 0x7FFF) as i16).to_le_bytes();
        let output: Vec<u8> = if is_split {
            let sums = [(&dry, 0), (&dry, 1), (&sent, 0), (&sent, 1)].into_iter();
            sums.flat_map(|(sum, side)| sum.iter().flat_map(move |pair| bytes(pair[side])))
                .collect()
        } else {
            dry.into_iter().flatten().flat_map(bytes).collect()
        };
        self.write_bytes(to, &output);
        self.spend(size as u32);
        0
    }
}

pub fn start(c: &mut Console) -> u32 {
    let [core, grain, voices, mode, rate] = [0, 1, 2, 3, 4].map(|i| c.a(i));
    if core == 0 || !core.is_multiple_of(64) {
        return BAD_ADDRESS;
    }
    if !(1..=VOICES as u32).contains(&voices) {
        return BAD_COUNT;
    }
    if !is_grain(grain) {
        return BAD_GRAIN;
    }
    if mode > 1 {
        return BAD_MODE;
    }
    if rate != 44_100 {
        return BAD_RATE;
    }
    c.kernel.mixer = Mixer {
        grain,
        is_split: mode == 1,
        ..Mixer::default()
    };
    0
}

pub fn mix(c: &mut Console) -> u32 {
    c.mix(None)
}

pub fn mix_with(c: &mut Console) -> u32 {
    let volume = [c.a(2), c.a(3)].map(|volume| volume.min(ONE) as i32);
    c.mix(Some(volume))
}

pub fn grain(c: &mut Console) -> u32 {
    c.kernel.mixer.grain
}

pub fn set_grain(c: &mut Console) -> u32 {
    let grain = c.a(1);
    if !is_grain(grain) {
        return BAD_GRAIN;
    }
    c.kernel.mixer.grain = grain;
    0
}

pub fn mode(c: &mut Console) -> u32 {
    c.kernel.mixer.is_split.into()
}

pub fn set_mode(c: &mut Console) -> u32 {
    let mode = c.a(1);
    if mode > 1 {
        return BAD_MODE;
    }
    c.kernel.mixer.is_split = mode == 1;
    0
}

/// A bit for each voice that has come to its end.
pub fn ended(c: &mut Console) -> u32 {
    c.kernel.mixer.ended
}

pub fn paused(c: &mut Console) -> u32 {
    let voices = c.kernel.mixer.voices.iter().enumerate();
    voices.fold(0, |bits, (i, voice)| bits | u32::from(voice.is_paused) << i)
}

pub fn pause(c: &mut Console) -> u32 {
    let (which, is_paused) = (c.a(1), c.a(2) != 0);
    for (i, voice) in c.kernel.mixer.voices.iter_mut().enumerate() {
        if which >> i & 1 != 0 {
            voice.is_paused = is_paused;
        }
    }
    0
}

/// Compressed samples.
pub fn set_samples(c: &mut Console) -> u32 {
    let [address, size, repeats] = [2, 3, 4].map(|i| c.a(i));
    let Some(voice) = c.voice() else {
        return BAD_VOICE;
    };
    if size == 0 || !size.is_multiple_of(16) {
        return BAD_SIZE;
    }
    if repeats > 1 {
        return BAD_REPEAT;
    }
    voice.source = source::COMPRESSED;
    (voice.address, voice.size) = (address, size);
    voice.repeat = if repeats == 1 { 0 } else { size };
    0
}

pub fn set_plain_samples(c: &mut Console) -> u32 {
    let [address, count, repeat] = [2, 3, 4].map(|i| c.a(i));
    let Some(voice) = c.voice() else {
        return BAD_VOICE;
    };
    if !(1..=0x1_0000).contains(&count) {
        return BAD_COUNT_OF_SAMPLES;
    }
    if repeat as i32 >= count as i32 {
        return BAD_REPEAT;
    }
    voice.source = source::PLAIN;
    // Below 0 it does not repeat.
    (voice.address, voice.size, voice.repeat) = (address, count, repeat.min(count));
    0
}

/// Waves without samples are silent: nobody knows how loud they are.
pub fn set_wave(c: &mut Console) -> u32 {
    let Some(voice) = c.voice() else {
        return BAD_VOICE;
    };
    voice.source = source::NOTHING;
    0
}

pub fn set_noise(c: &mut Console) -> u32 {
    if c.a(2) > 0x3F {
        return BAD_NOISE;
    }
    set_wave(c)
}

pub fn set_pitch(c: &mut Console) -> u32 {
    let pitch = c.a(2);
    let Some(voice) = c.voice() else {
        return BAD_VOICE;
    };
    if pitch > 4 * ONE {
        return BAD_PITCH;
    }
    voice.pitch = pitch;
    0
}

pub fn set_volume(c: &mut Console) -> u32 {
    let volume = [2, 3, 4, 5].map(|i| c.a(i) as i32);
    let Some(voice) = c.voice() else {
        return BAD_VOICE;
    };
    if volume.iter().any(|volume| volume.unsigned_abs() > ONE) {
        return BAD_VOLUME;
    }
    voice.volume = volume;
    0
}

pub fn set_envelope(c: &mut Console) -> u32 {
    let values = [c.a(2), c.a(3)];
    let Some(voice) = c.voice() else {
        return BAD_VOICE;
    };
    voice.set_envelope(values);
    0
}

/// Four values for the phases, of which the program changes those with a bit in the third
/// argument.
fn phases(c: &Console) -> impl Iterator<Item = (usize, u32)> + Clone {
    let which = c.a(2);
    let values = [3, 4, 5, 6].map(|i| c.a(i));
    let values = values.into_iter().enumerate();
    values.filter(move |&(phase, _)| which >> phase & 1 != 0)
}

pub fn set_curves(c: &mut Console) -> u32 {
    let mut values = phases(c);
    // Not every phase can go in every direction.
    let is_good = |(phase, value): (usize, u32)| match phase {
        0 => [curve::UP, curve::BENT, curve::FILL].contains(&(value as u8)),
        2 => true,
        _ => [curve::DOWN, curve::FADE, curve::DIRECT].contains(&(value as u8)),
    };
    let all = values.clone();
    let Some(voice) = c.voice() else {
        return BAD_VOICE;
    };
    if !values.all(|(phase, value)| value <= curve::DIRECT.into() && is_good((phase, value))) {
        return BAD_CURVE;
    }
    for (phase, value) in all {
        voice.curves[phase] = value as u8;
    }
    0
}

pub fn set_speeds(c: &mut Console) -> u32 {
    let values = phases(c);
    let Some(voice) = c.voice() else {
        return BAD_VOICE;
    };
    if values.clone().any(|(_, value)| value > 0x7FFF_FFFF) {
        return BAD_SPEED;
    }
    for (phase, value) in values {
        voice.rates[phase] = value;
    }
    0
}

pub fn set_sustain(c: &mut Console) -> u32 {
    let level = c.a(2);
    let Some(voice) = c.voice() else {
        return BAD_VOICE;
    };
    voice.sustain = level.min(HIGHEST);
    0
}

pub fn key_on(c: &mut Console) -> u32 {
    let number = c.a(1);
    let mut mixer = std::mem::take(&mut c.kernel.mixer);
    let voice = mixer.voices.get_mut(number as usize);
    let read = |at, bytes: &mut [u8]| c.copy_bytes(at, bytes);
    let result = match voice.map(|voice| voice.key_on(&read)) {
        None => BAD_VOICE,
        Some(false) => BAD_STATE,
        Some(true) => {
            mixer.ended &= !(1 << number);
            0
        }
    };
    c.kernel.mixer = mixer;
    result
}

pub fn key_off(c: &mut Console) -> u32 {
    match c.voice().map(Voice::key_off) {
        None => BAD_VOICE,
        Some(false) => BAD_STATE,
        Some(true) => 0,
    }
}

pub fn height(c: &mut Console) -> u32 {
    c.voice().map_or(BAD_VOICE, |voice| voice.height())
}

pub fn heights(c: &mut Console) -> u32 {
    let to = c.a(1);
    let heights = c.kernel.mixer.voices.map(|voice| voice.height());
    let bytes: Vec<u8> = heights.into_iter().flat_map(u32::to_le_bytes).collect();
    c.write_bytes(to, &bytes);
    0
}

pub fn set_reverb(c: &mut Console) -> u32 {
    let kind = c.a(1);
    if kind != NONE && kind > 8 {
        return BAD_EFFECT;
    }
    c.kernel.mixer.reverb.choose(kind);
    0
}

pub fn set_reverb_delay(c: &mut Console) -> u32 {
    let (delay, feedback) = (c.a(1), c.a(2));
    if delay > 127 {
        return BAD_DELAY;
    }
    if feedback > 127 {
        return BAD_FEEDBACK;
    }
    c.kernel.mixer.reverb.set_delay(delay, feedback);
    0
}

pub fn set_reverb_volume(c: &mut Console) -> u32 {
    let volume = [c.a(1), c.a(2)];
    if volume.iter().any(|&volume| volume > ONE) {
        return BAD_EFFECT_VOLUME;
    }
    c.kernel.mixer.volume = volume.map(|volume| volume as i32);
    0
}

pub fn switch_reverb(c: &mut Console) -> u32 {
    let (is_dry, is_wet) = (c.a(1) != 0, c.a(2) != 0);
    let mixer = &mut c.kernel.mixer;
    (mixer.is_dry, mixer.is_wet) = (is_dry, is_wet);
    0
}

#[cfg(test)]
#[path = "mixer_tests.rs"]
mod tests;
