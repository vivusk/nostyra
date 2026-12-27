//! The sound processor from the outside: mailboxes, its memory, the sound buffer.

mod accelerator;
mod beside;
mod bus;
mod calculate;
pub mod core;
mod execute;
mod rom;
#[cfg(test)]
mod tests;

use crate::console::{Console, Event, CPU_HZ};
use bus::{Bus, Devices};
use nostyra_core_kit::state_codec::{StateCodec, StateItem};

const CONTROL: u32 = 0x500A;
const ARAM_BYTES: usize = 16 * 1024 * 1024;
/// The sound processor has a sixth of the main processor's clock.
const CPU_CYCLES: u64 = 6;
/// Of the main processor, for a sample at 48 kHz.
pub const CYCLES_PER_STREAM_SAMPLE: u64 = CPU_HZ / 54_000_000 * 1124;

/// Bits of the control register.
mod control {
    pub const RESET: u16 = 1;
    pub const CALL: u16 = 1 << 1;
    pub const HALT: u16 = 1 << 2;
    pub const BUFFER_DONE: u16 = 1 << 3;
    pub const COPY_DONE: u16 = 1 << 5;
    pub const DSP_CALLS: u16 = 1 << 7;
    /// Starts at the built-in program. When it falls, a small program comes from main
    /// memory, and the start is there.
    pub const BUILT_IN: u16 = 1 << 11;
    pub const FLAGS: u16 = BUFFER_DONE | COPY_DONE | DSP_CALLS;
    /// The masks, one bit above each flag, and the way of starting.
    pub const KEPT: u16 = FLAGS << 1 | BUILT_IN;
}

pub struct Dsp {
    pub aram: Vec<u8>,
    pub core: core::Core,
    devices: Devices,
    /// Until when the processor has run, in cycles of the main one.
    ran_until: u64,
    blocks_left: u32,
    pub stream_since: u64,
    /// The finished sound, left and right, when somebody wants it.
    pub samples: Vec<i16>,
    pub record: bool,
}

impl Default for Dsp {
    fn default() -> Self {
        Self {
            aram: vec![0; ARAM_BYTES],
            core: core::Core::default(),
            devices: Devices::default(),
            ran_until: 0,
            blocks_left: 0,
            stream_since: 0,
            samples: Vec::new(),
            record: false,
        }
    }
}

impl StateItem for Dsp {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(&mut self.aram);
        codec.item(&mut self.core);
        codec.item(&mut self.devices);
        codec.item(&mut self.ran_until);
        codec.item(&mut self.blocks_left);
        codec.item(&mut self.stream_since);
    }
}

impl Dsp {
    /// After a state was loaded: a damaged one may have any time in it.
    pub fn bring_into_range(&mut self, now: u64) {
        self.ran_until = self.ran_until.max(now.saturating_sub(1_000_000));
        self.stream_since = self.stream_since.min(now);
    }

    /// What the processor met and does not know.
    pub fn unknown(&self) -> &[u16] {
        &self.devices.unknown
    }

    /// Cycles of the main processor that a sample lasts. The sound output divides the
    /// 54 MHz of the picture by 1124 or 1686, so its 48 and 32 kHz are a little faster:
    /// recordings beside another emulator drifted by 0.09 % with the round numbers.
    fn cycles_per_sample(hw: &crate::hw::Hw) -> u64 {
        if hw.get32(0x6C00) & 0x40 != 0 {
            CPU_HZ / 54_000_000 * 1686
        } else {
            CYCLES_PER_STREAM_SAMPLE
        }
    }

    /// Samples a second.
    pub fn rate(&self, hw: &crate::hw::Hw) -> u32 {
        let cycles = Self::cycles_per_sample(hw);
        ((CPU_HZ + cycles / 2) / cycles) as u32
    }
}

impl Console {
    /// Lets the sound processor catch up with the main one.
    pub fn run_dsp(&mut self) {
        let now = self.now();
        let dsp = &mut self.dsp;
        if dsp.core.halted {
            dsp.ran_until = now;
            return;
        }
        let cycles = now.saturating_sub(dsp.ran_until) / CPU_CYCLES;
        if cycles == 0 {
            return;
        }
        let mut bus = Bus {
            ram: &mut self.ram,
            aram: &mut dsp.aram,
            devices: &mut dsp.devices,
        };
        let too_far = dsp.core.run(&mut bus, cycles as i64);
        dsp.ran_until += (cycles + too_far as u64) * CPU_CYCLES;
        if std::mem::take(&mut dsp.devices.wrote) {
            self.rounds.end();
        }
        if std::mem::take(&mut dsp.devices.interrupt) {
            self.dsp_interrupt(control::DSP_CALLS);
        }
    }

    pub fn dsp_read(&mut self, at: u32) -> u16 {
        match at {
            0x5000 | 0x5002 | 0x5004 | 0x5006 | CONTROL => self.run_dsp(),
            _ => {}
        }
        let devices = &mut self.dsp.devices;
        match at {
            0x5000 => devices.to_dsp.high,
            0x5002 => devices.to_dsp.low,
            0x5004 => devices.to_cpu.high,
            0x5006 => devices.to_cpu.take_low(),
            CONTROL => {
                let core = &self.dsp.core;
                let called = core.pending & 1 << core::exception::FROM_CPU != 0;
                self.hw.get(at)
                    | if called { control::CALL } else { 0 }
                    | if core.halted { control::HALT } else { 0 }
            }
            0x5016 => 1,
            0x503A => self.dsp.blocks_left as u16,
            _ => self.hw.get(at),
        }
    }

    pub fn dsp_write(&mut self, at: u32, value: u16) {
        self.run_dsp();
        match at {
            0x5000 => self.dsp.devices.to_dsp.high = value & 0x7FFF,
            0x5002 => {
                self.dsp.devices.to_dsp.low = value;
                self.dsp.devices.to_dsp.high |= 0x8000;
            }
            CONTROL => {
                let old = self.hw.get(at);
                let flags = old & control::FLAGS & !value;
                self.hw.set(at, value & control::KEPT | flags);
                let core = &mut self.dsp.core;
                core.halted = value & control::HALT != 0;
                if value & control::CALL != 0 {
                    core.call_from_cpu();
                }
                if value & control::RESET != 0 {
                    core.start_over();
                } else if old & !value & control::BUILT_IN != 0 {
                    core.start_at_first_program(&self.ram);
                }
                self.look_for_interrupts();
            }
            0x502A => {
                self.hw.set(at, value);
                self.aram_copy();
            }
            0x5036 => {
                let started = value & 0x8000 != 0 && self.hw.get(at) & 0x8000 == 0;
                self.hw.set(at, value);
                if started {
                    self.start_audio_block();
                } else if value & 0x8000 == 0 {
                    self.cancel(Event::AudioBlock);
                }
            }
            _ => self.hw.set(at, value),
        }
    }

    fn dsp_interrupt(&mut self, flag: u16) {
        self.hw.set(CONTROL, self.hw.get(CONTROL) | flag);
        self.look_for_interrupts();
    }

    fn aram_copy(&mut self) {
        let (main, sound) = (self.hw.get32(0x5020), self.hw.get32(0x5024));
        let count = self.hw.get32(0x5028);
        let bytes = (count & 0x03FF_FFE0) as usize;
        let sound = sound as usize & 0x3FF_FFFF;
        let sound_end = (sound + bytes).min(ARAM_BYTES);
        let there = sound_end.saturating_sub(sound);
        if count >> 31 != 0 {
            let mut data = vec![0; bytes];
            if there != 0 {
                data[..there].copy_from_slice(&self.dsp.aram[sound..sound_end]);
            }
            if let Some(block) = self.ram_block(main, bytes) {
                block.copy_from_slice(&data);
            }
            self.forget_code(main, bytes as u32);
        } else if there != 0 {
            if let Some(block) = self.ram_block(main, bytes) {
                let data = block[..there].to_vec();
                self.dsp.aram[sound..sound_end].copy_from_slice(&data);
            }
        }
        self.hw.set32(0x5028, 0);
        self.dsp_interrupt(control::COPY_DONE);
    }

    /// The buffer of finished sound begins to play.
    fn start_audio_block(&mut self) {
        let blocks = u32::from(self.hw.get(0x5036) & 0x7FFF);
        self.dsp.blocks_left = 0;
        if self.dsp.record {
            let from = self.hw.get32(0x5030);
            let data = self
                .ram_block(from, blocks as usize * 32)
                .map(|b| b.to_vec())
                .unwrap_or_default();
            let samples = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_be_bytes([b[0], b[1]]));
            self.dsp.samples.extend(samples);
        }
        let frames = u64::from(blocks.max(1)) * 8;
        let cycles = frames * Dsp::cycles_per_sample(&self.hw);
        self.schedule(Event::AudioBlock, cycles);
        self.dsp_interrupt(control::BUFFER_DONE);
    }

    pub fn audio_block_done(&mut self) {
        if self.hw.get(0x5036) & 0x8000 != 0 {
            self.start_audio_block();
        }
    }
}
