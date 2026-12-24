//! A square wave with four duties; the first of the two channels also sweeps.

use nostyra_core_kit::state_fields;

use super::envelope::{Envelope, Length};
use super::synth::Synth;

/// Output during the eight steps of a period, first step in bit 0.
const DUTIES: [u8; 4] = [0b1000_0000, 0b1000_0001, 0b1110_0001, 0b0111_1110];
/// Below this many clocks per step the tone is far above hearing: only its average counts.
const ULTRASONIC: u32 = 16;

pub struct Square {
    pub enabled: bool,
    pub length: Length,
    pub envelope: Envelope,
    duty: u8,
    frequency: u16,
    /// Clocks until the next of the eight steps.
    timer: u32,
    position: u8,
    has_sweep: bool,
    sweep: u8,
    sweep_timer: u8,
    sweep_active: bool,
    /// The sweep calculated downwards since the start: going back up ends the note.
    sweep_fell: bool,
    shadow: u16,
}

state_fields!(Square: enabled, length, envelope, duty, frequency, timer, position, has_sweep,
    sweep, sweep_timer, sweep_active, sweep_fell, shadow);

impl Square {
    pub fn new(has_sweep: bool) -> Self {
        Self {
            enabled: false,
            length: Length::new(64),
            envelope: Envelope::default(),
            duty: 0,
            frequency: 0,
            timer: 8192,
            position: 0,
            has_sweep,
            sweep: 0,
            sweep_timer: 0,
            sweep_active: false,
            sweep_fell: false,
            shadow: 0,
        }
    }

    /// For states from damaged files.
    pub fn repair(&mut self) {
        self.envelope.repair();
        self.frequency &= 0x7FF;
        self.shadow &= 0x7FF;
        self.position &= 7;
    }

    /// For states from damaged files.
    pub fn repair_times(&mut self) {
        self.timer = self.timer.min(1 << 14);
    }

    fn period(&self) -> u32 {
        4 * (2048 - u32::from(self.frequency & 0x7FF))
    }

    fn is_high(&self) -> bool {
        DUTIES[usize::from(self.duty & 3)] >> (self.position & 7) & 1 != 0
    }

    pub fn digital(&self) -> u8 {
        if self.enabled && self.is_high() {
            self.envelope.volume
        } else {
            0
        }
    }

    pub fn output(&self, synth: &Synth) -> i32 {
        if !self.envelope.converter_on() {
            return 0;
        }
        if self.enabled && self.period() < ULTRASONIC {
            let high = DUTIES[usize::from(self.duty & 3)].count_ones() as i32;
            let volume = i32::from(self.envelope.volume);
            return synth.level(0) + (synth.level(1) - synth.level(0)) * volume * high / 8;
        }
        synth.level(self.digital())
    }

    pub fn run(&mut self, from: u64, to: u64, synth: &mut Synth, channel: usize) {
        if !self.enabled {
            return;
        }
        let period = self.period();
        let time = (to - from) as u32;
        if time < self.timer {
            self.timer -= time;
            return;
        }
        if synth.is_silent(channel) || self.envelope.volume == 0 || period < ULTRASONIC {
            let after = time - self.timer;
            self.position = (self.position as u32 + 1 + after / period) as u8 & 7;
            self.timer = period - after % period;
            return;
        }
        let (low, high) = (synth.level(0), synth.level(self.envelope.volume));
        let duty = DUTIES[usize::from(self.duty & 3)];
        let mut at = from + u64::from(self.timer);
        let mut was = self.is_high();
        while at <= to {
            self.position = (self.position + 1) & 7;
            let is = duty >> self.position & 1 != 0;
            if is != was {
                synth.set(channel, at, if is { high } else { low });
                was = is;
            }
            at += u64::from(period);
        }
        self.timer = (at - to) as u32;
    }

    pub fn write(&mut self, register: u8, value: u8, between: bool) {
        match register {
            0 if self.has_sweep => {
                self.sweep = value;
                if self.sweep_fell && value & 8 == 0 {
                    self.enabled = false;
                }
            }
            1 => {
                self.duty = value >> 6;
                self.length.set(value);
            }
            2 => {
                self.envelope.write(value, self.enabled);
                self.enabled &= self.envelope.converter_on();
            }
            3 => self.frequency = self.frequency & 0x700 | u16::from(value),
            4 => {
                self.frequency = self.frequency & 0xFF | u16::from(value & 7) << 8;
                self.length.control(value, between, &mut self.enabled);
                if value & 0x80 != 0 {
                    self.start();
                }
            }
            _ => {}
        }
    }

    fn start(&mut self) {
        // The two lowest bits of the timer keep running.
        self.timer = self.period() + (self.timer & 3);
        self.enabled = self.envelope.converter_on();
        self.envelope.start();
        if self.has_sweep {
            self.shadow = self.frequency;
            self.sweep_fell = false;
            self.sweep_timer = self.sweep_reload();
            self.sweep_active = self.sweep & 0x77 != 0;
            if self.sweep & 7 != 0 {
                self.next_frequency();
            }
        }
    }

    fn sweep_reload(&self) -> u8 {
        match self.sweep >> 4 & 7 {
            0 => 8,
            period => period,
        }
    }

    /// Ends the note if the frequency leaves its range.
    fn next_frequency(&mut self) -> u16 {
        let change = self.shadow >> (self.sweep & 7);
        if self.sweep & 8 != 0 {
            self.sweep_fell = true;
            return self.shadow - change;
        }
        let next = self.shadow + change;
        if next > 0x7FF {
            self.enabled = false;
        }
        next
    }

    pub fn tick_sweep(&mut self) {
        if self.sweep_timer > 1 {
            self.sweep_timer -= 1;
            return;
        }
        self.sweep_timer = self.sweep_reload();
        if !self.sweep_active || self.sweep & 0x70 == 0 {
            return;
        }
        let next = self.next_frequency();
        if next <= 0x7FF && self.sweep & 7 != 0 {
            (self.shadow, self.frequency) = (next, next);
            self.next_frequency();
        }
    }
}
