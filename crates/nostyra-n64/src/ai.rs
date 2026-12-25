//! The Audio Interface: plays samples from RAM.
//!
//! What is heard depends on the state of the machine only: at any time, some sample of a
//! buffer is due, and the output is worked out from it and those before. So nothing has to
//! be kept for the sound to go on in a loaded state, and frames that nobody hears can be
//! left out.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::console::{interrupt, Console, Event, CPU_CLOCK, NEVER};
use crate::save_state::fields;
use crate::sound::{Fade, Filter, Sample, POINTS};

/// The clock of video and sound.
pub const NTSC_CLOCK: u64 = 48_681_812;
pub const PAL_CLOCK: u64 = 49_656_530;

/// Samples per second for the frontend, whatever the game uses.
pub const RATE: u64 = 48_000;
/// Time between two of them, in eighths of a CPU cycle: a whole number.
const STEP: u64 = CPU_CLOCK * 8 / RATE;
/// How exactly a place between two samples of the game is known.
const PLACE_BITS: u32 = 24;

/// Where the addresses of a buffer have their late carry.
const CARRY: u32 = 0x2000;

/// 64 K samples at the lowest rate take less time.
const LONGEST_BUFFER: u64 = 1 << 32;
/// No game leaves a pause of this length.
const FARTHEST: i128 = 1 << 60;

/// Samples that are kept from before the buffer: as many as the filter needs, and those
/// between two samples of the output.
const HISTORY: usize = POINTS + 4;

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
    /// The last buffer that started ends at a multiple of 8 KiB. The hardware is late with the
    /// carry then, and adds it to the address of the next one. The games' libraries take it off
    /// beforehand.
    carry: bool,
    /// The rate that the buffer started with.
    playing_rate: u32,
    /// When the buffer started, or when the last one had ended.
    begins: u64,
    pub ends: u64,
    /// What was played before that.
    history: [Sample; HISTORY],
    /// The rest is not in the state. Interleaved stereo samples for the frontend.
    pub samples: Vec<i16>,
    /// All before this time is in `samples`.
    heard_until: u64,
    filter: Filter,
    fade: Fade,
}

impl Ai {
    pub fn new() -> Self {
        Self {
            address: 0,
            enabled: false,
            rate: 1103,
            playing: None,
            waiting: None,
            carry: false,
            playing_rate: 1103,
            begins: 0,
            ends: 0,
            history: [[0; 2]; HISTORY],
            samples: Vec::new(),
            heard_until: 0,
            filter: Filter::new(),
            fade: Fade::default(),
        }
    }
}

impl Ai {
    /// See `Console::mend_times`. Returns when the buffer ends.
    pub fn mend(&mut self, now: u64) -> u64 {
        self.begins = self.begins.min(now);
        self.ends = self.ends.min(now + LONGEST_BUFFER);
        self.playing.map_or(NEVER, |_| self.ends)
    }
}

nostyra_core_kit::state_fields!(Buffer: address, length);

impl StateItem for Ai {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        fields!(
            codec,
            self,
            address,
            enabled,
            carry,
            rate,
            playing_rate,
            begins,
            ends,
            history
        );
        for buffer in [&mut self.playing, &mut self.waiting] {
            let mut is_there = buffer.is_some();
            let mut value = buffer.unwrap_or_default();
            codec.field("is there", &mut is_there);
            codec.field("buffer", &mut value);
            *buffer = is_there.then_some(value);
        }
        if codec.is_loading() {
            self.rate &= 0x3FFF;
            self.playing_rate &= 0x3FFF;
            for buffer in [&mut self.playing, &mut self.waiting].into_iter().flatten() {
                buffer.address &= 0x00FF_FFF8;
                buffer.length = (buffer.length & 0x3_FFF8).max(8);
            }
        }
    }
}

impl Console {
    /// The time of one byte is the first number divided by the second one, in cycles.
    fn cycles_per_byte(&self) -> (u64, u64) {
        let clock = if self.cartridge.is_pal {
            PAL_CLOCK
        } else {
            NTSC_CLOCK
        };
        // Four bytes per sample.
        (u64::from(self.ai.playing_rate + 1) * CPU_CLOCK, clock * 4)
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

    fn play(&mut self, mut buffer: Buffer, now: u64) {
        self.leave_buffer(now);
        if self.ai.carry {
            buffer.address = (buffer.address + CARRY) & 0x00FF_FFF8;
        }
        self.ai.carry = (buffer.address + buffer.length).is_multiple_of(CARRY);
        self.ai.playing = Some(buffer);
        self.ai.playing_rate = self.ai.rate;
        let (cycles, bytes) = self.cycles_per_byte();
        self.ai.ends = now + u64::from(buffer.length) * cycles / bytes;
        self.schedule(Event::Ai, self.ai.ends);
        self.interrupt(interrupt::AI);
    }

    pub(crate) fn finish_ai(&mut self) {
        if self.ai.playing.is_none() {
            return;
        }
        self.leave_buffer(self.ai.ends);
        if let Some(next) = self.ai.waiting.take() {
            self.play(next, self.ai.ends);
        }
    }

    /// The buffer, or the time without one, is over.
    fn leave_buffer(&mut self, now: u64) {
        self.hear_until(now);
        let end = match self.ai.playing {
            Some(buffer) => i64::from(buffer.length / 4),
            None => self.place_at(now * 8) >> PLACE_BITS,
        };
        if let Some(buffer) = self.ai.playing {
            let length = buffer.length.min(HISTORY as u32 * 4);
            let from = buffer.address + buffer.length - length;
            self.before_reading(from as usize, length as usize);
        }
        self.ai.history = std::array::from_fn(|n| self.sample(end - (HISTORY - n) as i64));
        self.ai.playing = None;
        self.ai.begins = now;
    }

    /// Which sample since the start of the buffer is due at a time in eighths of a cycle.
    fn place_at(&self, time: u64) -> i64 {
        let (cycles, bytes) = self.cycles_per_byte();
        let gone = i128::from(time) - i128::from(self.ai.begins) * 8;
        let place = ((gone * i128::from(bytes)) << PLACE_BITS).div_euclid(i128::from(cycles) * 32);
        place.clamp(-FARTHEST, FARTHEST) as i64
    }

    /// A sample by its number in the buffer. Behind the end, the last one stays.
    fn sample(&self, n: i64) -> Sample {
        let ai = &self.ai;
        match ai.playing {
            Some(buffer) if n >= 0 => {
                let n = n.min(i64::from(buffer.length / 4) - 1) as u32;
                let both = self.ram.read32(buffer.address + n * 4);
                [(both >> 16) as i16, both as i16]
            }
            _ => ai.history[(n + HISTORY as i64).clamp(0, HISTORY as i64 - 1) as usize],
        }
    }

    /// The output from a place on, before the fade.
    fn listen(&mut self, first: i64, step: i64, count: usize, mut to: impl FnMut(&mut Ai, Sample)) {
        let from = (first >> PLACE_BITS) - (POINTS as i64 - 1);
        let last = (first + step * (count as i64 - 1)) >> PLACE_BITS;
        if let Some(buffer) = self.ai.playing {
            let start = buffer.address + from.clamp(0, i64::from(buffer.length / 4) - 1) as u32 * 4;
            let end = buffer.address + last.clamp(0, i64::from(buffer.length / 4) - 1) as u32 * 4;
            self.before_reading(start as usize, (end - start) as usize + 4);
        }
        // One more place, because the filter rounds up at times.
        let input: Vec<Sample> = (from..=last + 1).map(|n| self.sample(n)).collect();
        for n in 0..count as i64 {
            let place = first + step * n - (from << PLACE_BITS);
            let at = (place >> PLACE_BITS) as usize - (POINTS - 1);
            let between = place as u32 & ((1 << PLACE_BITS) - 1);
            let output = self
                .ai
                .filter
                .apply(&input[at..at + POINTS], between >> (PLACE_BITS - 8));
            to(&mut self.ai, output);
        }
    }

    /// Before a frame that is heard. The sound goes on from where the last such frame ended,
    /// even if this is another place in the game: the difference is faded out.
    pub(crate) fn start_to_hear(&mut self) {
        self.ai.heard_until = self.clock;
        let mut now = [0; 2];
        self.listen(self.place_at(self.clock * 8), 0, 1, |_, sample| {
            now = sample
        });
        self.ai.fade.go_on_from(now);
    }

    /// After it.
    pub(crate) fn stop_to_hear(&mut self) {
        self.hear_until(self.clock);
        self.listen(self.place_at(self.clock * 8), 0, 1, |ai, sample| {
            ai.fade.remember(sample);
        });
    }

    fn hear_until(&mut self, now: u64) {
        if !self.outputs.audio || now <= self.ai.heard_until {
            return;
        }
        let first = (self.ai.heard_until * 8).div_ceil(STEP);
        let count = (now * 8).div_ceil(STEP) - first;
        self.ai.heard_until = now;
        if count == 0 {
            return;
        }
        let (cycles, bytes) = self.cycles_per_byte();
        let step = (u128::from(STEP * bytes) << PLACE_BITS) / (u128::from(cycles) * 32);
        let first = self.place_at(first * STEP);
        self.listen(first, step as i64, count as usize, |ai, sample| {
            let sample = ai.fade.apply(sample);
            ai.samples.extend(sample);
        });
    }
}
