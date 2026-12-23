//! S-DSP: mixes eight voices, noise and echo at ~32 kHz.
//!
//! Samples are made in batches between register accesses, one voice at a time, so each
//! voice's state stays in CPU registers for the whole batch.

use crate::dsp_tables::{gaussian, COUNTER_RANGE, RATE_OFFSETS, RATE_PERIODS};
use crate::dsp_voice::{Phase, Voice, VoiceSetup};

const MAIN_VOLUME_L: usize = 0x0C;
const MAIN_VOLUME_R: usize = 0x1C;
const ECHO_VOLUME_L: usize = 0x2C;
const ECHO_VOLUME_R: usize = 0x3C;
const KEY_ON: usize = 0x4C;
const KEY_OFF: usize = 0x5C;
const FLAGS: usize = 0x6C;
const VOICE_END: usize = 0x7C;
const ECHO_FEEDBACK: usize = 0x0D;
const PITCH_MODULATION: usize = 0x2D;
const NOISE_ON: usize = 0x3D;
const ECHO_ON: usize = 0x4D;
const DIRECTORY: usize = 0x5D;
const ECHO_START: usize = 0x6D;
const ECHO_DELAY: usize = 0x7D;

/// Most samples mixed in one go; sizes the stack buffers.
const BATCH: usize = 64;

pub struct Dsp {
    pub registers: [u8; 128],
    pub voices: [Voice; 8],
    /// Shared envelope / noise counter, counts down once per sample.
    pub counter: u16,
    pub noise: u16,
    /// Keys written but not yet seen by the voices.
    pub new_keys: u8,
    pub echo_offset: u16,
    pub echo_length: u16,
    pub echo_history: [[i32; 2]; 8],
    pub echo_history_at: u8,
    pub kernel: Box<[[i16; 4]; 256]>,
    /// Interleaved stereo samples not yet taken by the frontend.
    pub output: Vec<i16>,
}

/// Samples until a rate next steps, counting the coming one as 0.
pub fn samples_to_step(counter: u16, rate: usize) -> u32 {
    let period = RATE_PERIODS[rate];
    if period == 0 {
        return u32::MAX;
    }
    u32::from((counter + RATE_OFFSETS[rate]) % period)
}

fn clamp16(value: i32) -> i32 {
    value.clamp(-0x8000, 0x7FFF)
}

impl Dsp {
    pub fn new() -> Self {
        let mut dsp = Self {
            registers: [0; 128],
            voices: Default::default(),
            counter: 0,
            noise: 0x4000,
            new_keys: 0,
            echo_offset: 0,
            echo_length: 0,
            echo_history: [[0; 2]; 8],
            echo_history_at: 0,
            kernel: gaussian(),
            output: Vec::with_capacity(2048),
        };
        // FF6 waits for the echo delay it finds here at power-on; zero means four seconds.
        dsp.registers[ECHO_DELAY] = 0x0F;
        dsp.reset();
        dsp
    }

    pub fn reset(&mut self) {
        self.registers[FLAGS] = 0xE0;
        self.voices = Default::default();
        self.new_keys = 0;
        self.echo_offset = 0;
        self.noise = 0x4000;
    }

    pub fn write(&mut self, address: u8, value: u8) {
        let address = usize::from(address);
        self.registers[address] = value;
        match address {
            KEY_ON => self.new_keys = value,
            // Any write acknowledges all end flags.
            VOICE_END => self.registers[VOICE_END] = 0,
            _ => {}
        }
    }

    fn signed(&self, register: usize) -> i32 {
        i32::from(self.registers[register] as i8)
    }

    /// Makes `samples` stereo samples.
    pub fn run(&mut self, ram: &mut [u8; 0x1_0000], mut samples: usize) {
        while samples > 0 {
            let mut batch = samples.min(BATCH);
            if self.keys_waiting() {
                // The chip looks at the keys on every second sample only.
                if self.counter & 1 == 0 {
                    self.poll_keys();
                    batch = batch.min(2);
                } else {
                    batch = 1;
                }
            }
            self.run_batch(ram, batch);
            samples -= batch;
        }
    }

    /// Whether the next look at the key registers would change a voice.
    fn keys_waiting(&self) -> bool {
        let off = self.registers[KEY_OFF];
        self.new_keys != 0
            || off != 0
                && (0..8).any(|i| off >> i & 1 != 0 && self.voices[i].phase != Phase::Release)
    }

    /// A key-on wins over a key-off seen at the same time; a key-off that is still there two
    /// samples later ends the note. Music programs rely on it: many write the key-on first
    /// and take back the previous key-off right after.
    fn poll_keys(&mut self) {
        let on = std::mem::take(&mut self.new_keys);
        let off = self.registers[KEY_OFF];
        for (index, voice) in self.voices.iter_mut().enumerate() {
            if on >> index & 1 != 0 {
                voice.key_on();
            } else if off >> index & 1 != 0 {
                voice.key_off();
            }
        }
    }

    fn run_batch(&mut self, ram: &mut [u8; 0x1_0000], count: usize) {
        let mut mix = [[0i32; 2]; BATCH];
        let mut echo = [[0i32; 2]; BATCH];
        let mut noise = [0i32; BATCH];
        // Output of the previous voice, for pitch modulation.
        let mut previous = [0i32; BATCH];
        if self.registers[FLAGS] & 0x80 != 0 {
            self.voices.iter_mut().for_each(Voice::silence);
        }
        self.run_noise(&mut noise[..count]);
        let directory = u16::from(self.registers[DIRECTORY]) << 8;
        for index in 0..8 {
            let mask = 1u8 << index;
            let has = |register: usize| self.registers[register] & mask != 0;
            let base = index << 4;
            let setup = VoiceSetup {
                volume: [self.signed(base), self.signed(base | 1)],
                pitch: u16::from_le_bytes([self.registers[base | 2], self.registers[base | 3]])
                    & 0x3FFF,
                directory_entry: directory.wrapping_add(u16::from(self.registers[base | 4]) << 2),
                adsr: [self.registers[base | 5], self.registers[base | 6]],
                gain: self.registers[base | 7],
                modulated: index > 0 && has(PITCH_MODULATION),
                feeds_modulation: index < 7 && self.registers[PITCH_MODULATION] & mask << 1 != 0,
                noise: has(NOISE_ON),
                echo: has(ECHO_ON),
                counter: self.counter,
            };
            let voice = &mut self.voices[index];
            let ended = voice.run(
                &setup,
                ram,
                &self.kernel,
                &noise[..count],
                &mut previous[..count],
                &mut mix[..count],
                &mut echo[..count],
            );
            let (envelope, output) = (voice.envelope_register(), voice.output_register());
            self.registers[base | 8] = envelope;
            self.registers[base | 9] = output;
            self.registers[VOICE_END] = self.registers[VOICE_END]
                & !(u8::from(voice.just_started) << index)
                | u8::from(ended) << index;
            voice.just_started = false;
        }
        self.mix_down(ram, &mix[..count], &echo[..count]);
        let step = count as u16;
        self.counter = if self.counter >= step {
            self.counter - step
        } else {
            self.counter + COUNTER_RANGE - step
        };
    }

    fn run_noise(&mut self, buffer: &mut [i32]) {
        let used = self.registers[NOISE_ON] != 0;
        let rate = usize::from(self.registers[FLAGS] & 0x1F);
        let mut wait = samples_to_step(self.counter, rate);
        let period = u32::from(RATE_PERIODS[rate]);
        if !used && wait >= buffer.len() as u32 {
            return;
        }
        for sample in buffer {
            if wait == 0 {
                let feedback = (self.noise << 13) ^ (self.noise << 14);
                self.noise = feedback & 0x4000 ^ self.noise >> 1;
                wait = period;
            }
            wait = wait.wrapping_sub(1);
            *sample = i32::from((self.noise << 1) as i16);
        }
    }

    fn mix_down(&mut self, ram: &mut [u8; 0x1_0000], mix: &[[i32; 2]], echo: &[[i32; 2]]) {
        let main = [self.signed(MAIN_VOLUME_L), self.signed(MAIN_VOLUME_R)];
        let wet = [self.signed(ECHO_VOLUME_L), self.signed(ECHO_VOLUME_R)];
        let feedback = self.signed(ECHO_FEEDBACK);
        let taps: [i32; 8] = std::array::from_fn(|tap| self.signed(tap << 4 | 0xF));
        let flags = self.registers[FLAGS];
        let (muted, echo_writes) = (flags & 0x40 != 0, flags & 0x20 == 0);
        let start = u16::from(self.registers[ECHO_START]) << 8;
        for (dry, send) in mix.iter().zip(echo) {
            let at = start.wrapping_add(self.echo_offset);
            let bytes: [usize; 4] = std::array::from_fn(|i| usize::from(at.wrapping_add(i as u16)));
            let newest = usize::from(self.echo_history_at);
            self.echo_history[newest] = [
                i32::from(i16::from_le_bytes([ram[bytes[0]], ram[bytes[1]]]) >> 1),
                i32::from(i16::from_le_bytes([ram[bytes[2]], ram[bytes[3]]]) >> 1),
            ];
            let filtered = self.filter_echo(&taps, newest);
            self.echo_history_at = (self.echo_history_at + 1) & 7;

            let mut frame = [0i16; 2];
            for side in 0..2 {
                let dry = clamp16((dry[side] * main[side]) >> 7);
                let sum = clamp16(dry + ((filtered[side] * wet[side]) >> 7));
                frame[side] = if muted { 0 } else { sum as i16 };
            }
            self.output.extend_from_slice(&frame);

            if echo_writes {
                for side in 0..2 {
                    let value = clamp16(send[side] + ((filtered[side] * feedback) >> 7)) & !1;
                    let [low, high] = (value as i16).to_le_bytes();
                    ram[bytes[side * 2]] = low;
                    ram[bytes[side * 2 + 1]] = high;
                }
            }
            self.advance_echo();
        }
    }

    /// 8-tap FIR over the echo history; only the last tap's sum saturates.
    fn filter_echo(&self, taps: &[i32; 8], newest: usize) -> [i32; 2] {
        let mut sums = [0i32; 2];
        for (tap, factor) in taps.iter().enumerate() {
            // Tap 0 is the oldest sample.
            let sample = self.echo_history[(newest + 1 + tap) & 7];
            for side in 0..2 {
                let term = (sample[side] * factor) >> 6;
                sums[side] = if tap == 7 {
                    clamp16(i32::from(sums[side] as i16) + i32::from(term as i16))
                } else {
                    sums[side] + term
                };
            }
        }
        [sums[0] & !1, sums[1] & !1]
    }

    fn advance_echo(&mut self) {
        if self.echo_offset == 0 {
            self.echo_length = u16::from(self.registers[ECHO_DELAY] & 0xF) << 11;
        }
        self.echo_offset += 4;
        if self.echo_offset >= self.echo_length {
            self.echo_offset = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether voice 0 is heard after a key-on during a key-off that ends `gap` samples
    /// later, with the key-on `early` samples into the chip's two-sample rhythm.
    fn sounds(early: usize, gap: usize) -> bool {
        let mut ram = Box::new([0u8; 0x1_0000]);
        // Directory at $0100, one looping block of a loud square wave at $0200.
        ram[0x100..0x104].copy_from_slice(&[0, 2, 0, 2]);
        ram[0x200..0x209].copy_from_slice(&[0xB3, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99]);
        let mut dsp = Dsp::new();
        for (register, value) in [
            (FLAGS, 0x20),
            (DIRECTORY, 1),
            (MAIN_VOLUME_L, 0x7F),
            (0x00, 0x7F),
            (0x03, 0x10),
            (0x05, 0xFF),
            (0x06, 0xE0),
            (KEY_OFF, 1),
        ] {
            dsp.write(register as u8, value);
        }
        dsp.run(&mut ram, 2 + early);
        dsp.write(KEY_ON as u8, 1);
        dsp.run(&mut ram, gap);
        dsp.write(KEY_OFF as u8, 0);
        dsp.output.clear();
        dsp.run(&mut ram, 100);
        dsp.output.iter().any(|sample| sample.unsigned_abs() > 1000)
    }

    #[test]
    fn a_key_off_taken_back_right_after_the_key_on_does_not_end_the_note() {
        assert!(sounds(0, 0) && sounds(1, 0));
        assert!(sounds(0, 1) && sounds(1, 1));
        assert!(!sounds(0, 4) && !sounds(1, 4));
    }
}
