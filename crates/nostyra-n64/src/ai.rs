//! The Audio Interface: plays samples from RAM.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::console::{interrupt, Console, Event, CPU_CLOCK};
use crate::save_state::fields;

/// The clock of video and sound.
pub const NTSC_CLOCK: u64 = 48_681_812;
pub const PAL_CLOCK: u64 = 49_656_530;

#[derive(Clone, Copy, Default)]
struct Buffer {
    address: u32,
    length: u32,
}

pub struct Ai {
    address: u32,
    enabled: bool,
    rate: u32,
    playing: Option<Buffer>,
    waiting: Option<Buffer>,
    ends: u64,
    /// Interleaved stereo samples for the frontend.
    pub samples: Vec<i16>,
}

impl Ai {
    pub fn new() -> Self {
        Self {
            address: 0,
            enabled: false,
            rate: 1103,
            playing: None,
            waiting: None,
            ends: 0,
            samples: Vec::new(),
        }
    }
}

nostyra_core_kit::state_fields!(Buffer: address, length);

impl StateItem for Ai {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        fields!(codec, self, address, enabled, rate, ends);
        for buffer in [&mut self.playing, &mut self.waiting] {
            let mut is_there = buffer.is_some();
            let mut value = buffer.unwrap_or_default();
            codec.field("is there", &mut is_there);
            codec.field("buffer", &mut value);
            *buffer = is_there.then_some(value);
        }
    }
}

impl Console {
    fn cycles_per_byte(&self) -> (u64, u64) {
        let clock = if self.cartridge.is_pal {
            PAL_CLOCK
        } else {
            NTSC_CLOCK
        };
        // Four bytes per sample.
        (u64::from(self.ai.rate + 1) * CPU_CLOCK, clock * 4)
    }

    pub(crate) fn read_ai(&mut self, register: u32, now: u64) -> u32 {
        let status = (u32::from(self.ai.waiting.is_some()) * 0x8000_0001)
            | (u32::from(self.ai.playing.is_some()) << 30)
            | u32::from(self.ai.enabled) << 25
            | 0x0110_0000;
        if register == 3 {
            return status;
        }
        let (cycles, bytes) = self.cycles_per_byte();
        let left = self.ai.ends.saturating_sub(now) * bytes / cycles;
        match self.ai.playing {
            Some(buffer) => (left as u32).min(buffer.length) & !7,
            None => 0,
        }
    }

    pub(crate) fn write_ai(&mut self, register: u32, value: u32, now: u64) {
        match register {
            0 => self.ai.address = value & 0x00FF_FFF8,
            1 => {
                let buffer = Buffer {
                    address: self.ai.address,
                    length: value & 0x3_FFF8,
                };
                if buffer.length == 0 {
                } else if self.ai.playing.is_none() {
                    self.play(buffer, now);
                } else {
                    self.ai.waiting = Some(buffer);
                }
            }
            2 => self.ai.enabled = value & 1 != 0,
            3 => {
                self.mi_interrupts &= !interrupt::AI;
                self.next_event = 0;
            }
            4 => self.ai.rate = value & 0x3FFF,
            _ => {}
        }
    }

    fn play(&mut self, buffer: Buffer, now: u64) {
        self.ai.playing = Some(buffer);
        let (cycles, bytes) = self.cycles_per_byte();
        self.ai.ends = now + u64::from(buffer.length) * cycles / bytes;
        self.schedule(Event::Ai, self.ai.ends);
        self.interrupt(interrupt::AI);
        if self.outputs.audio {
            self.before_reading(buffer.address as usize, buffer.length as usize);
            let samples =
                (0..buffer.length / 2).map(|n| self.ram.read16(buffer.address + n * 2) as i16);
            self.ai.samples.extend(samples);
        }
    }

    pub(crate) fn finish_ai(&mut self) {
        self.ai.playing = None;
        if let Some(next) = self.ai.waiting.take() {
            self.play(next, self.ai.ends);
        }
    }
}
