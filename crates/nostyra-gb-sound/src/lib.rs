//! The Game Boy's sound chip: two square waves, a wave table and noise.
//!
//! This crate stands alone. It knows registers by their number, time in clocks of
//! 4.19 MHz and nothing about the machine around it, so that the cores of the Game Boy and
//! of the Game Boy Advance, which has the same four channels, can both use it.
//!
//! What the owner has to do:
//! - `write` and `read` with the current time, and `finish` once a frame. In between nothing
//!   runs: channels catch up when something about them changes.
//! - `set_next_tick` if the console starts in the middle of a count, and `restart_divider`
//!   when its divider restarts. The Game Boy Advance needs neither.
//! - `set_muted` while nobody listens.
//! - `sync` for save states, on the Game Boy Advance `sync_advance` right behind it, and
//!   after every load `repair_times` with the clock of the state.
//!
//! Save states: `since` in a field list means the version of the core that owns the state,
//! and the two cores count their own. What only one console has therefore goes into a list
//! of its own, like that of `sync_advance`. A new field for both needs a version of its own
//! for the sound, saved by both cores.
#![deny(unsafe_code)]

mod envelope;
mod noise;
mod square;
mod synth;
mod wave;

#[cfg(test)]
mod tests;

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use envelope::Length;
use noise::Noise;
use square::Square;
use synth::Synth;
pub use synth::SAMPLE_RATE;
use wave::Wave;

/// The divider clocks lengths, sweep and envelopes 512 times a second.
const TICK: u64 = 8192;

/// Differences between the consoles that programs can notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    GameBoy,
    Color,
    /// The Game Boy Advance: a wave table of two banks, and two more channels, which play
    /// samples that the owner brings.
    Advance,
}

impl Model {
    /// Length counters live through switching the chip off, and can be set while it is.
    fn keeps_lengths(self) -> bool {
        match self {
            Self::GameBoy => true,
            Self::Color | Self::Advance => false,
        }
    }

    /// Two banks of samples, and two channels for the owner's samples.
    fn is_advanced(self) -> bool {
        match self {
            Self::GameBoy | Self::Color => false,
            Self::Advance => true,
        }
    }

    /// Restarting the wave channel at the wrong moment damages its samples.
    fn scrambles_samples(self) -> bool {
        match self {
            Self::GameBoy => true,
            Self::Color | Self::Advance => false,
        }
    }

    /// Bits of 0x10 to 0x26 that programs cannot read, and what they show.
    fn hide(self, at: usize, value: u8) -> u8 {
        match self {
            Self::GameBoy | Self::Color => value | UNREADABLE[at],
            Self::Advance => match at {
                // The bits for the two banks and for three quarters of the volume.
                0x0A | 0x0C => value & 0xE0,
                _ => value & !UNREADABLE[at],
            },
        }
    }
}

/// Register numbers, the low byte of the address.
const NR10: u8 = 0x10;
const NR50: u8 = 0x24;
const NR51: u8 = 0x25;
const NR52: u8 = 0x26;
const WAVE_RAM: u8 = 0x30;
/// Bits of 0x10 to 0x26 that always read as 1.
const UNREADABLE: [u8; 23] = [
    0x80, 0x3F, 0x00, 0xFF, 0xBF, 0xFF, 0x3F, 0x00, 0xFF, 0xBF, 0x7F, 0xFF, 0x9F, 0xFF, 0xBF, 0xFF,
    0xFF, 0x00, 0x00, 0xBF, 0x00, 0x00, 0x70,
];

pub struct Sound {
    model: Model,
    /// How much louder than on the Game Boy the four channels are.
    ratio: i32,
    /// Levels of the two sample channels.
    direct: [i32; 2],
    /// Everything up to here has been played.
    clock: u64,
    next_tick: u64,
    /// The next of the eight steps of a tick.
    step: u8,
    on: bool,
    registers: [u8; UNREADABLE.len()],
    squares: [Square; 2],
    wave: Wave,
    noise: Noise,
    synth: Synth,
}

state_fields!(Sound: clock, next_tick, step, on, registers, squares, wave, noise);

impl Sound {
    /// Silent and switched off, with the divider at zero.
    pub fn new(model: Model) -> Self {
        Self {
            model,
            ratio: 1,
            direct: [0; 2],
            clock: 0,
            next_tick: TICK,
            step: 0,
            on: false,
            registers: [0; UNREADABLE.len()],
            squares: [Square::new(true), Square::new(false)],
            wave: Wave::default(),
            noise: Noise::default(),
            synth: Synth::new(model),
        }
    }

    /// The same at a later time than zero, with the divider at zero then.
    pub fn new_at(model: Model, clock: u64) -> Self {
        let mut sound = Self::new(model);
        (sound.clock, sound.next_tick) = (clock, clock + TICK);
        sound.synth.resume(clock);
        sound
    }

    /// Muted sound costs next to nothing; registers behave as ever.
    #[inline]
    pub fn set_muted(&mut self, muted: bool) {
        if self.synth.muted && !muted {
            self.synth.resume(self.clock);
        }
        self.synth.muted = muted;
        self.show_levels();
    }

    /// Interleaved stereo samples of all finished frames; the owner empties the buffer.
    #[inline]
    pub fn samples(&mut self) -> &mut Vec<i16> {
        &mut self.synth.samples
    }

    /// Ends a frame: samples up to `clock` are ready.
    #[inline]
    pub fn finish(&mut self, clock: u64) {
        self.run_to(clock);
        self.synth.finish(clock);
    }

    /// The divider starts again at zero. `falls` says that the bit which clocks the channels
    /// was set, which makes it fall.
    pub fn restart_divider(&mut self, clock: u64, falls: bool) {
        self.run_to(clock);
        if falls {
            self.tick();
            self.show_levels();
        }
        self.next_tick = clock + TICK;
    }

    /// The first clocking of the channels, for a machine that starts in mid-count.
    #[inline]
    pub fn set_next_tick(&mut self, clock: u64) {
        self.next_tick = clock;
    }

    /// When the lengths, envelopes and the sweep are next counted after `clock`.
    pub fn next_tick(&mut self, clock: u64) -> u64 {
        self.run_to(clock);
        self.next_tick
    }

    fn run_to(&mut self, clock: u64) {
        while self.next_tick <= clock {
            self.run_channels(self.next_tick);
            self.tick();
            self.show_levels();
            self.next_tick += TICK;
        }
        self.run_channels(clock);
    }

    fn run_channels(&mut self, to: u64) {
        let from = self.clock;
        if to <= from {
            return;
        }
        let [first, second] = &mut self.squares;
        first.run(from, to, &mut self.synth, 0);
        second.run(from, to, &mut self.synth, 1);
        self.wave.run(from, to, &mut self.synth);
        self.noise.run(from, to, &mut self.synth);
        self.clock = to;
    }

    fn tick(&mut self) {
        if !self.on {
            return;
        }
        if self.step & 1 == 0 {
            self.squares[0].length.tick(&mut self.squares[0].enabled);
            self.squares[1].length.tick(&mut self.squares[1].enabled);
            self.wave.length.tick(&mut self.wave.enabled);
            self.noise.length.tick(&mut self.noise.enabled);
        }
        if self.step & 3 == 2 {
            self.squares[0].tick_sweep();
        }
        if self.step == 7 {
            self.squares[0].envelope.tick();
            self.squares[1].envelope.tick();
            self.noise.envelope.tick();
        }
        self.step = (self.step + 1) & 7;
    }

    /// Reports the channels' levels after a change that is not part of their waves.
    fn show_levels(&mut self) {
        if self.synth.muted {
            return;
        }
        let levels = [
            self.squares[0].output(&self.synth),
            self.squares[1].output(&self.synth),
            self.wave.output(&self.synth),
            self.noise.output(&self.synth),
        ];
        let [volume, routing] = [NR50, NR51].map(|r| self.registers[usize::from(r - NR10)]);
        for (channel, level) in levels.into_iter().enumerate() {
            let gain = |side: u8, volume: u8| {
                let is_routed = i32::from(routing >> (side + channel as u8) & 1);
                is_routed * i32::from((volume & 7) + 1) * self.ratio
            };
            // The left side has the upper bits of both registers.
            self.synth.gains[channel] = [gain(4, volume >> 4), gain(0, volume)];
            self.synth.set(channel, self.clock, level);
        }
        if self.model.is_advanced() {
            for (index, level) in self.direct.into_iter().enumerate() {
                self.synth.set(4 + index, self.clock, level);
            }
        }
    }

    /// The Game Boy Advance's mixer: how loud the four channels are together, and for each
    /// of the two sample channels the volume left and right. A channel of the Game Boy at
    /// full volume swings by 240 times `ratio`, a sample channel by its samples times this.
    pub fn set_mixer(&mut self, ratio: i32, direct: [[i32; 2]; 2], clock: u64) {
        self.run_to(clock);
        self.ratio = ratio;
        self.synth.gains[4..].copy_from_slice(&direct);
        self.show_levels();
    }

    /// A sample channel changes its level. Unlike all else this may be reported late, as long
    /// as it belongs to the present frame.
    #[inline]
    pub fn set_direct(&mut self, index: usize, level: i8, clock: u64) {
        self.direct[index & 1] = i32::from(level);
        self.synth.set(4 + (index & 1), clock, i32::from(level));
    }

    pub fn read(&mut self, register: u8, clock: u64) -> u8 {
        self.run_to(clock);
        self.value(register, clock)
    }

    /// The same for all registers from 0x10 to 0x3F at once.
    pub fn read_all(&mut self, clock: u64) -> [u8; 0x30] {
        self.run_to(clock);
        std::array::from_fn(|at| self.value(NR10 + at as u8, clock))
    }

    /// Call `run_to` first.
    #[inline]
    fn value(&mut self, register: u8, clock: u64) -> u8 {
        match register {
            NR52 => {
                let playing = [
                    self.squares[0].enabled,
                    self.squares[1].enabled,
                    self.wave.enabled,
                    self.noise.enabled,
                ];
                let playing = (0..4).fold(0, |bits, i| bits | u8::from(playing[i]) << i);
                let unused = self.model.hide(usize::from(NR52 - NR10), 0);
                unused | u8::from(self.on) << 7 | playing
            }
            NR10..NR52 => {
                let at = usize::from(register - NR10);
                self.model.hide(at, self.registers[at])
            }
            WAVE_RAM..=0x3F => self.wave.read_ram(register, clock, self.model),
            _ => 0xFF,
        }
    }

    /// What the four channels put out right now, two per byte (registers of the Color).
    pub fn digital_outputs(&mut self, clock: u64) -> [u8; 2] {
        self.run_to(clock);
        let [first, second] = &self.squares;
        [
            first.digital() | second.digital() << 4,
            self.wave.digital() | self.noise.digital() << 4,
        ]
    }

    pub fn write(&mut self, register: u8, value: u8, clock: u64) {
        self.run_to(clock);
        match register {
            WAVE_RAM..=0x3F => self.wave.write_ram(register, value, clock, self.model),
            NR52 => self.switch(value & 0x80 != 0),
            NR10..NR52 if self.on => {
                self.registers[usize::from(register - NR10)] = value;
                self.write_channel(register, value);
            }
            // The Game Boy's length counters can be set even while it is off.
            0x11 | 0x16 | 0x1B | 0x20 if self.model.keeps_lengths() => {
                self.length(register).set(value);
            }
            _ => {}
        }
        self.show_levels();
    }

    fn length(&mut self, register: u8) -> &mut Length {
        match register {
            0x11 => &mut self.squares[0].length,
            0x16 => &mut self.squares[1].length,
            0x1B => &mut self.wave.length,
            _ => &mut self.noise.length,
        }
    }

    fn switch(&mut self, on: bool) {
        if self.on == on {
            return;
        }
        self.on = on;
        self.step = 0;
        self.registers = [0; UNREADABLE.len()];
        if !on {
            let lengths = [0x11, 0x16, 0x1B, 0x20].map(|r| self.length(r).left);
            self.squares = [Square::new(true), Square::new(false)];
            self.wave.power_off();
            self.noise = Noise::default();
            if self.model.keeps_lengths() {
                for (register, left) in [0x11, 0x16, 0x1B, 0x20].into_iter().zip(lengths) {
                    self.length(register).left = left;
                }
            }
        }
    }

    fn write_channel(&mut self, register: u8, value: u8) {
        // Lengths count on every second step. Between two of those, switching the counter
        // on counts once at once.
        let between = self.step & 1 != 0;
        match register {
            0x10..=0x14 => self.squares[0].write(register - 0x10, value, between),
            0x15..=0x19 => self.squares[1].write(register - 0x15, value, between),
            0x1A..=0x1E => {
                self.wave
                    .write(register - 0x1A, value, between, self.clock, self.model);
            }
            0x1F..=0x23 => self.noise.write(register - 0x1F, value, between),
            _ => {}
        }
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>) {
        StateItem::sync(self, codec);
        if codec.is_loading() {
            self.step &= 7;
            self.squares.iter_mut().for_each(Square::repair);
            self.wave.repair();
            self.noise.repair();
            self.synth.resume(self.clock);
            self.show_levels();
        }
    }

    /// The part of the state that only the Game Boy Advance has.
    pub fn sync_advance(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("second_bank", &mut self.wave.second);
        codec.field("direct", &mut self.direct);
        if codec.is_loading() {
            self.direct = self.direct.map(|level| level.clamp(-128, 127));
            self.show_levels();
        }
    }

    /// Times from a damaged file must not make the catch-up loops run for ages.
    pub fn repair_times(&mut self, clock: u64) {
        let near = self.clock.clamp(clock.saturating_sub(16 * TICK), clock);
        if near != self.clock {
            self.clock = near;
            self.synth.resume(near);
        }
        self.next_tick = self.next_tick.clamp(near, near + TICK);
        self.squares.iter_mut().for_each(Square::repair_times);
        self.wave.repair_times();
        self.noise.repair_times();
    }
}
