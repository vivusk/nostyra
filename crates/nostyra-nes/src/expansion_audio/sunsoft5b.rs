//! Sunsoft 5B: a YM2149 with three squares, noise and an envelope.

use nostyra_core_kit::state_fields;

use super::{repair_timer, Chip};

/// CPU cycles to a step of the tone counters.
const PRESCALER: i32 = 16;
/// A voice at full volume, next to 3570 for one of the console's pulses.
const LOUDEST: f64 = 12_900.0;
/// Decibels between the 32 steps of the volume.
const STEP: f64 = 1.5;

pub struct Sunsoft5b {
    selected: u8,
    registers: [u8; 16],
    tones: [u16; 3],
    high: [bool; 3],
    noise: u16,
    noise_bits: u32,
    envelope: u32,
    envelope_step: u8,
    /// Bit 0: falling, 1: stopped.
    envelope_phase: u8,
    next: i32,
    volumes: [i32; 32],
}

state_fields!(Sunsoft5b: selected, registers, tones, high, noise, noise_bits, envelope,
    envelope_step, envelope_phase, next);

impl Default for Sunsoft5b {
    fn default() -> Self {
        Self {
            selected: 0,
            registers: [0; 16],
            tones: [0; 3],
            high: [false; 3],
            noise: 0,
            noise_bits: 1,
            envelope: 0,
            envelope_step: 0,
            envelope_phase: 2,
            next: 0,
            volumes: std::array::from_fn(|step| match step {
                0 | 1 => 0,
                _ => (LOUDEST * 10f64.powf(-STEP * (31 - step) as f64 / 20.0)).round() as i32,
            }),
        }
    }
}

const FALLING: u8 = 1;
const STOPPED: u8 = 2;

impl Sunsoft5b {
    fn word(&self, low: usize) -> u16 {
        u16::from(self.registers[low]) | u16::from(self.registers[low + 1]) << 8
    }

    fn step_envelope(&mut self) {
        let shape = self.registers[13];
        if self.envelope_phase & STOPPED != 0 {
            return;
        }
        if self.envelope_step < 31 {
            self.envelope_step += 1;
            return;
        }
        // The end of a ramp: go on, turn round or stop.
        if shape & 8 == 0 {
            // Stops at silence whichever way it went.
            self.envelope_phase = FALLING | STOPPED;
            return;
        }
        if shape & 2 != 0 {
            self.envelope_phase ^= FALLING;
        }
        if shape & 1 != 0 {
            self.envelope_phase |= STOPPED;
        } else {
            self.envelope_step = 0;
        }
    }

    fn envelope_volume(&self) -> usize {
        let step = usize::from(self.envelope_step & 31);
        if self.envelope_phase & FALLING != 0 {
            31 - step
        } else {
            step
        }
    }
}

impl Chip for Sunsoft5b {
    fn write(&mut self, address: u16, value: u8, _clock: i32) {
        match address & 0xE000 {
            0xC000 => self.selected = value & 0xF,
            0xE000 => {
                self.registers[usize::from(self.selected)] = value;
                if self.selected == 13 {
                    self.envelope = 0;
                    self.envelope_step = 0;
                    self.envelope_phase = if value & 4 != 0 { 0 } else { FALLING };
                }
            }
            _ => {}
        }
    }

    fn next(&self) -> i32 {
        self.next
    }

    fn step(&mut self) {
        self.next += PRESCALER;
        for voice in 0..3 {
            self.tones[voice] = self.tones[voice].saturating_add(1);
            if self.tones[voice] >= (self.word(voice * 2) & 0xFFF).max(1) {
                self.tones[voice] = 0;
                self.high[voice] = !self.high[voice];
            }
        }
        self.noise += 1;
        if self.noise >= 2 * u16::from(self.registers[6] & 0x1F).max(1) {
            self.noise = 0;
            let bit = (self.noise_bits ^ self.noise_bits >> 3) & 1;
            self.noise_bits = self.noise_bits >> 1 | bit << 16;
        }
        self.envelope += 1;
        if self.envelope >= u32::from(self.word(11)).max(1) {
            self.envelope = 0;
            self.step_envelope();
        }
    }

    fn level(&self) -> i32 {
        let mixer = self.registers[7];
        (0..3)
            .map(|voice| {
                let tone = self.high[voice] || mixer >> voice & 1 != 0;
                let noise = self.noise_bits & 1 != 0 || mixer >> (voice + 3) & 1 != 0;
                let volume = self.registers[8 + voice];
                match () {
                    () if !(tone && noise) => 0,
                    () if volume & 0x10 != 0 => self.volumes[self.envelope_volume()],
                    () => self.volumes[usize::from(volume & 0xF) * 2 + 1],
                }
            })
            .sum()
    }

    fn finish_frame(&mut self, cycles: i32) {
        self.next -= cycles;
    }

    fn repair(&mut self, clock: i32) {
        repair_timer(&mut self.next, clock);
        self.selected &= 0xF;
        self.noise = self.noise.min(0x40);
    }
}
