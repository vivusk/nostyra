//! Konami VRC7: six voices of frequency modulation, a YM2413 without its drums.

use nostyra_core_kit::state_fields;

use super::vrc7_tables::{waves, INSTRUMENTS, KEY_SCALE, MULTIPLES, PATTERNS};
use super::{repair_timer, Chip};

/// CPU cycles per sample of the chip.
const SAMPLE: i32 = 36;
/// The loudest an operator gets.
pub const FULL: i16 = 2047;
/// Scale of a voice, over 1024.
const VOLUME: i32 = 4600;
/// The loudest modulator moves the carrier by four periods either way.
const DEPTH: i32 = 2;
/// The quietest step of the envelope.
const OFF: u8 = 127;

const ATTACK: u8 = 0;
const DECAY: u8 = 1;
const SUSTAIN: u8 = 2;
const RELEASE: u8 = 3;

#[derive(Default)]
struct Operator {
    phase: u32,
    /// Attenuation in steps of 0.375 dB.
    envelope: u8,
    stage: u8,
    /// The last two samples, for feedback.
    outputs: [i16; 2],
}

state_fields!(Operator: phase, envelope, stage, outputs);

#[derive(Default)]
struct Voice {
    /// Modulator and carrier.
    operators: [Operator; 2],
    frequency: u16,
    octave: u8,
    key: bool,
    sustain: bool,
    instrument: u8,
    volume: u8,
}

state_fields!(Voice: operators, frequency, octave, key, sustain, instrument, volume);

#[derive(Default)]
pub struct Vrc7Sound {
    selected: u8,
    custom: [u8; 8],
    voices: [Voice; 6],
    /// Samples since the start: clocks envelopes, tremolo and vibrato.
    time: u32,
    level: i32,
    next: i32,
    silenced: bool,
}

state_fields!(Vrc7Sound: selected, custom, voices, time, level, next, silenced);

impl Voice {
    /// One sample. `patch` holds the instrument's registers.
    fn sample(&mut self, patch: &[u8; 8], time: u32) -> i32 {
        let feedback = patch[3] & 7;
        let [last, before] = self.operators[0].outputs.map(i32::from);
        let bend = if feedback == 0 {
            0
        } else {
            ((last + before) * DEPTH) >> (9 - feedback)
        };
        let modulator = self.operator(0, patch, time, bend);
        self.operators[0].outputs = [modulator as i16, last as i16];
        self.operator(1, patch, time, modulator * DEPTH)
    }

    fn operator(&mut self, number: usize, patch: &[u8; 8], time: u32, bend: i32) -> i32 {
        self.step_envelope(number, patch, time);
        let flags = patch[number];
        let vibrato = if flags & 0x40 != 0 {
            self.vibrato(time)
        } else {
            0
        };
        let frequency = (i32::from(self.frequency) * 2 + vibrato) as u32;
        let step = (frequency * MULTIPLES[usize::from(flags & 0xF)]) << self.octave >> 3;
        let operator = &mut self.operators[number];
        operator.phase = operator.phase.wrapping_add(step) & 0x3_FFFF;
        if operator.envelope >= OFF {
            return 0;
        }
        let (base, half) = if number == 0 {
            (i32::from(patch[2] & 0x3F) * 2, patch[3] & 0x08 != 0)
        } else {
            (i32::from(self.volume) * 8, patch[3] & 0x10 != 0)
        };
        let tremolo = if flags & 0x80 != 0 { tremolo(time) } else { 0 };
        let quieter = i32::from(operator.envelope) + base + tremolo;
        let phase = (operator.phase >> 8) as i32 + bend;
        waves().sample(
            phase,
            quieter + self.key_scale(patch[2 + number] >> 6),
            half,
        )
    }

    fn vibrato(&self, time: u32) -> i32 {
        let depth = i32::from(self.frequency >> 6 & 7);
        let place = time >> 10 & 7;
        let size = match place & 3 {
            0 => 0,
            2 => depth,
            _ => depth >> 1,
        };
        if place & 4 != 0 {
            -size
        } else {
            size
        }
    }

    fn key_scale(&self, amount: u8) -> i32 {
        const OCTAVE: i32 = 16;
        if amount == 0 {
            return 0;
        }
        let full = KEY_SCALE[usize::from(self.frequency >> 5 & 0xF)];
        (full - OCTAVE * (7 - i32::from(self.octave))).max(0) >> (3 - amount)
    }

    fn step_envelope(&mut self, number: usize, patch: &[u8; 8], time: u32) {
        let flags = patch[number];
        let [attack_decay, sustain_release] = [patch[4 + number], patch[6 + number]];
        let holds = flags & 0x20 != 0;
        let stage = self.operators[number].stage;
        let rate = match stage {
            ATTACK => attack_decay >> 4,
            DECAY => attack_decay & 0xF,
            SUSTAIN if holds => 0,
            SUSTAIN => sustain_release & 0xF,
            _ if self.sustain => 5,
            _ if holds => sustain_release & 0xF,
            _ => 7,
        };
        let key = self.octave << 1 | (self.frequency >> 8) as u8;
        let faster = if flags & 0x10 != 0 { key } else { key >> 2 };
        let operator = &mut self.operators[number];
        if rate > 0 {
            let rate = (rate * 4 + faster).min(63);
            let steps = envelope_steps(rate, time);
            if stage != ATTACK {
                operator.envelope = (operator.envelope + steps).min(OFF);
            } else if rate >= 60 {
                operator.envelope = 0;
            } else {
                for _ in 0..steps {
                    let left = operator.envelope;
                    operator.envelope = left.saturating_sub((left >> 2) + 1);
                }
            }
        }
        if stage == ATTACK && operator.envelope == 0 {
            operator.stage = DECAY;
        } else if stage == DECAY && operator.envelope >= (sustain_release >> 4) * 8 {
            operator.stage = SUSTAIN;
        }
    }

    fn set_key(&mut self, on: bool) {
        if on && !self.key {
            for operator in &mut self.operators {
                operator.phase = 0;
                operator.envelope = OFF;
                operator.stage = ATTACK;
            }
        } else if !on && self.key {
            // The modulator goes on as it is.
            self.operators[1].stage = RELEASE;
        }
        self.key = on;
    }
}

/// How far an envelope of this rate moves in the sample `time`.
fn envelope_steps(rate: u8, time: u32) -> u8 {
    const EVERY_SAMPLE: u8 = 13;
    let (octave, between) = (rate >> 2, usize::from(rate & 3));
    let shift = EVERY_SAMPLE.saturating_sub(octave);
    if time & ((1 << shift) - 1) != 0 {
        return 0;
    }
    let counts = PATTERNS[between] >> (time >> shift & 7) & 1;
    match octave {
        ..=EVERY_SAMPLE => counts,
        14 => 1 + if between == 0 { 0 } else { counts },
        _ => 2,
    }
}

/// 3.7 Hz, 0 to 13 steps of 0.375 dB.
fn tremolo(time: u32) -> i32 {
    let place = (time >> 6) % 210;
    (place.min(210 - place) >> 3) as i32
}

impl Chip for Vrc7Sound {
    fn write(&mut self, address: u16, value: u8, _clock: i32) {
        match address & 0xF038 {
            0x9010 => self.selected = value,
            0x9030 => {
                let register = usize::from(self.selected);
                if let Some(byte) = self.custom.get_mut(register) {
                    *byte = value;
                }
                let Some(voice) = self.voices.get_mut(register & 0xF) else {
                    return;
                };
                match register >> 4 {
                    1 => voice.frequency = voice.frequency & 0x100 | u16::from(value),
                    2 => {
                        voice.frequency = voice.frequency & 0xFF | u16::from(value & 1) << 8;
                        voice.octave = value >> 1 & 7;
                        voice.sustain = value & 0x20 != 0;
                        voice.set_key(value & 0x10 != 0);
                    }
                    3 => (voice.instrument, voice.volume) = (value >> 4, value & 0xF),
                    _ => {}
                }
            }
            0xE000 | 0xE020 => self.silenced = value & 0x40 != 0,
            _ => {}
        }
    }

    fn next(&self) -> i32 {
        self.next
    }

    fn step(&mut self) {
        self.next += SAMPLE;
        self.time = self.time.wrapping_add(1);
        let mut sum = 0;
        for voice in &mut self.voices {
            let silent = |operator: &Operator| operator.envelope >= OFF;
            if !voice.key && silent(&voice.operators[1]) {
                continue;
            }
            let patch = match voice.instrument.checked_sub(1) {
                Some(number) => &INSTRUMENTS[usize::from(number).min(14)],
                None => &self.custom,
            };
            sum += voice.sample(patch, self.time);
        }
        self.level = if self.silenced {
            0
        } else {
            (sum * VOLUME) >> 10
        };
    }

    fn level(&self) -> i32 {
        self.level
    }

    fn finish_frame(&mut self, cycles: i32) {
        self.next -= cycles;
    }

    fn repair(&mut self, clock: i32) {
        repair_timer(&mut self.next, clock);
        for voice in &mut self.voices {
            voice.octave &= 7;
            voice.frequency &= 0x1FF;
            voice.volume &= 0xF;
            for operator in &mut voice.operators {
                operator.envelope &= OFF;
                operator.outputs = operator.outputs.map(|o| o.clamp(-FULL, FULL));
            }
        }
        let loudest = (i32::from(FULL) * self.voices.len() as i32 * VOLUME) >> 10;
        self.level = self.level.clamp(-loudest - 1, loudest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A state must bring back every level that the chip reaches, or the sound clicks.
    #[test]
    fn loading_a_state_keeps_the_loudest_levels() {
        let mut chip = Vrc7Sound::default();
        // All voices at full volume with the same note of a custom instrument.
        let mut write = |register: u8, value: u8| {
            chip.write(0x9010, register, 0);
            chip.write(0x9030, value, 0);
        };
        for (register, value) in [0x21, 0x21, 0x3F, 0, 0xF0, 0xF0, 0, 0]
            .into_iter()
            .enumerate()
        {
            write(register as u8, value);
        }
        for voice in 0..6 {
            write(0x30 | voice, 0);
            write(0x10 | voice, 0x80);
            write(0x20 | voice, 0x18);
        }
        let mut loudest = 0;
        for _ in 0..2000 {
            chip.step();
            let level = chip.level();
            loudest = loudest.max(level.abs());
            chip.repair(chip.next);
            assert_eq!(chip.level(), level);
        }
        assert!(loudest > 0x8000, "{loudest}");
    }
}
