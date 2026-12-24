//! Sound: the Game Boy's four channels and two that play samples from buffers.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};
use nostyra_gb_sound::{Model, Sound as GameBoySound};

pub use nostyra_gb_sound::SAMPLE_RATE;

/// The Game Boy part counts in its own clocks: four of ours.
const SLOWER: u32 = 2;
const BUFFER: usize = 32;
/// A buffer asks for more when it is half empty.
const HALF: u8 = 16;

/// The mixer's register, and its two bits that empty the buffers.
const RESETS: u16 = 0x8800;

#[derive(Default)]
struct Buffer {
    bytes: [u8; BUFFER],
    first: u8,
    count: u8,
    /// Played last; it goes on until the next one.
    sample: i8,
    /// Asks for sixteen bytes.
    asks: bool,
}

state_fields!(Buffer: bytes, first, count, sample, asks);

impl Buffer {
    fn push(&mut self, byte: u8) {
        if usize::from(self.count) < BUFFER {
            let at = usize::from(self.first + self.count) % BUFFER;
            self.bytes[at] = byte;
            self.count += 1;
        }
    }

    #[inline]
    fn next(&mut self) -> Option<i8> {
        self.asks |= self.count <= HALF + 1;
        if self.count == 0 {
            return None;
        }
        self.sample = self.bytes[usize::from(self.first) % BUFFER] as i8;
        self.first = (self.first + 1) % BUFFER as u8;
        self.count -= 1;
        Some(self.sample)
    }
}

pub struct Sound {
    chip: GameBoySound,
    buffers: [Buffer; 2],
    mixer: u16,
    bias: u16,
    on: bool,
    muted: bool,
}

/// The Game Boy's number of a register, by the low byte of the address here.
fn game_boy_register(address: u32) -> Option<u8> {
    Some(match address & 0xFF {
        0x60 => 0x10,
        at @ 0x62..=0x65 => at as u8 - 0x51,
        at @ 0x68..=0x69 => at as u8 - 0x52,
        at @ 0x6C..=0x6D => at as u8 - 0x54,
        0x70 => 0x1A,
        at @ 0x72..=0x75 => at as u8 - 0x57,
        at @ 0x78..=0x79 => at as u8 - 0x58,
        at @ 0x7C..=0x7D => at as u8 - 0x5A,
        at @ 0x80..=0x81 => at as u8 - 0x5C,
        0x84 => 0x26,
        at @ 0x90..=0x9F => at as u8 - 0x60,
        _ => return None,
    })
}

impl Sound {
    pub fn new(clock: u64) -> Self {
        Self {
            chip: GameBoySound::new_at(Model::Advance, clock >> SLOWER),
            buffers: Default::default(),
            mixer: 0,
            bias: 0x200,
            on: false,
            muted: false,
        }
    }

    /// Starts again at `clock`; finished samples stay.
    pub fn reset(&mut self, clock: u64) {
        let samples = std::mem::take(self.samples());
        let muted = self.muted;
        *self = Self::new(clock);
        *self.samples() = samples;
        self.set_muted(muted);
    }

    pub fn samples(&mut self) -> &mut Vec<i16> {
        self.chip.samples()
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        self.chip.set_muted(muted);
    }

    pub fn finish(&mut self, clock: u64) {
        self.chip.finish(clock >> SLOWER);
    }

    pub fn set_bias(&mut self, bias: u16) {
        self.bias = bias;
    }

    pub fn read(&mut self, register: u32, clock: u64) -> u16 {
        match register {
            0x82 => self.mixer,
            0x88 => self.bias,
            _ => {
                let mut byte =
                    |at| game_boy_register(at).map_or(0, |at| self.chip.read(at, clock >> SLOWER));
                u16::from_le_bytes([byte(register), byte(register + 1)])
            }
        }
    }

    /// Up to when a register stays as it is, if no program writes to it.
    pub fn steady_until(&mut self, register: u32, clock: u64) -> u64 {
        // Channels fall silent when their lengths or the sweep are counted. The samples of the
        // wave never change by themselves: the open bank is the same while both play in turn.
        if register == 0x84 {
            self.chip.next_tick(clock >> SLOWER) << SLOWER
        } else {
            u64::MAX
        }
    }

    pub fn write(&mut self, register: u32, value: u16, clock: u64) {
        match register {
            0x82 => {
                self.mixer = value & !RESETS & 0x770F;
                for (index, buffer) in self.buffers.iter_mut().enumerate() {
                    if value >> (11 + 4 * index) & 1 != 0 {
                        (buffer.first, buffer.count) = (0, 0);
                    }
                }
                self.mix(clock);
            }
            0x88 => self.bias = value & 0xC3FE,
            _ => {
                let [low, high] = value.to_le_bytes();
                self.write_byte(register, low, clock);
                self.write_byte(register + 1, high, clock);
            }
        }
    }

    pub fn write_byte(&mut self, register: u32, value: u8, clock: u64) {
        let half = 8 * (register & 1);
        let joined = |old: u16| old & !(0xFF << half) | u16::from(value) << half;
        match register {
            0x82 | 0x83 => self.write(0x82, joined(self.mixer), clock),
            0x88 | 0x89 => self.write(0x88, joined(self.bias), clock),
            _ => {
                if register == 0x84 {
                    self.on = value & 0x80 != 0;
                    if !self.on {
                        self.buffers = Default::default();
                        self.mix(clock);
                    }
                }
                if let Some(register) = game_boy_register(register) {
                    self.chip.write(register, value, clock >> SLOWER);
                }
            }
        }
    }

    /// Takes over the mixer's register.
    fn mix(&mut self, clock: u64) {
        let ratio = [1, 2, 4, 4][usize::from(self.mixer & 3)];
        let direct = [0, 1].map(|index| {
            let volume = if self.mixer >> (2 + index) & 1 != 0 {
                16
            } else {
                8
            };
            // Left has the upper of the two bits.
            [9, 8].map(|bit| i32::from(self.mixer >> (bit + 4 * index) & 1) * volume)
        });
        let clock = clock >> SLOWER;
        for (index, buffer) in self.buffers.iter().enumerate() {
            self.chip.set_direct(index, buffer.sample, clock);
        }
        self.chip.set_mixer(ratio, direct, clock);
    }

    /// Bytes for the buffer at 0xA0 or at 0xA4.
    pub fn feed(&mut self, register: u32, bytes: &[u8]) {
        let buffer = &mut self.buffers[usize::from(register & 4 != 0)];
        for &byte in bytes {
            buffer.push(byte);
        }
    }

    /// The timer that a buffer plays by.
    fn timer(&self, index: usize) -> usize {
        usize::from(self.mixer >> (10 + 4 * index) & 1)
    }

    /// A timer overflowed `count` times, the first time at `first`.
    pub fn play_samples(&mut self, timer: usize, first: u64, period: u64, count: u64) {
        if !self.on {
            return;
        }
        for index in 0..2 {
            if self.timer(index) != timer {
                continue;
            }
            let buffer = &mut self.buffers[index];
            for i in 0..count.min(BUFFER as u64 + 1) {
                let Some(sample) = buffer.next() else { break };
                if !self.muted {
                    let clock = (first + i * period) >> SLOWER;
                    self.chip.set_direct(index, sample, clock);
                }
            }
            if self.muted {
                // Only the last one matters: it is there when the sound comes back.
                self.chip.set_direct(index, buffer.sample, first >> SLOWER);
            }
        }
    }

    /// How many more overflows of a timer pass before the one that makes a buffer ask;
    /// `fed` says which buffers a DMA waits for.
    pub fn overflows_until_request(&self, timer: usize, fed: [bool; 2]) -> Option<u64> {
        (0..2)
            .filter(|&index| self.on && fed[index] && self.timer(index) == timer)
            .map(|index| u64::from(self.buffers[index].count.saturating_sub(HALF + 1)))
            .min()
    }

    pub fn wants_samples(&mut self, index: usize) -> bool {
        std::mem::take(&mut self.buffers[index].asks)
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>, clock: u64) {
        self.chip.sync(codec);
        self.chip.sync_advance(codec);
        self.buffers.sync(codec);
        codec.field("mixer", &mut self.mixer);
        codec.field("bias", &mut self.bias);
        codec.field("on", &mut self.on);
        if codec.is_loading() {
            for buffer in &mut self.buffers {
                buffer.first %= BUFFER as u8;
                buffer.count = buffer.count.min(BUFFER as u8);
            }
            self.chip.repair_times(clock >> SLOWER);
            self.mix(clock);
        }
    }
}
