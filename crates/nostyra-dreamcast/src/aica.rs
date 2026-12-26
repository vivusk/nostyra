//! The sound chip: 64 channels, three timers, its interrupts for both processors, and the
//! calendar. Its own processor is in `arm.rs`, a channel in `voice.rs`.
//!
//! The chip lives in steps of one sample, 44,100 a second, and is brought up to date when
//! somebody looks at it, at fixed times, and at the end of a picture. What it does depends
//! only on the time, not on how often that happens:
//! - its processor carries on what it has used too much of a step;
//! - channels are played late and in one go, but always before one of their registers or a
//!   part of memory that is being played changes. The effects follow with the same samples.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::arm::Arm;
use crate::bus::{Bus, Event, CLOCK};
use crate::dsp::{self, Dsp, FROM_DISC, LANES};
use crate::memory::zeroed;
use crate::music::Stream;
use crate::voice::{pan_gains, send_gain, Lane, Settings, Voice};

pub const SOUND_RAM: usize = 2 << 20;
pub const SAMPLE_RATE: u32 = 44_100;
const VOICES: usize = 64;
/// 16 bits each, four bytes apart.
const REGISTERS: usize = 0x8000 / 4;
const PAGE: usize = 0x1000;
/// Seconds from 1950 to the start of the machine's clock, a day in 2026.
const FIRST_DAY: u32 = 2_398_377_600;

// Offsets of registers.
/// Levels and sides of the effects.
const RETURNS: u32 = 0x2000;
/// The same for the music of the disc.
const DISC_RETURNS: u32 = 0x2040;
const MASTER: u32 = 0x2800;
const RING: u32 = 0x2804;
const MIDI: u32 = 0x2808;
const WATCHED: u32 = 0x280C;
const WATCHED_LEVEL: u32 = 0x2810;
const WATCHED_POSITION: u32 = 0x2814;
const DMA_START: u32 = 0x288C;
const TIMER_A: u32 = 0x2890;
const TIMER_C: u32 = 0x2898;
/// Interrupts for its own processor: which are wanted, which wait, and which are done.
const OWN_WANTED: u32 = 0x289C;
const OWN_WAITING: u32 = 0x28A0;
const OWN_DONE: u32 = 0x28A4;
/// Three registers with one bit each of the level of an interrupt.
const LEVELS: u32 = 0x28A8;
/// The same for the main processor.
const MAIN_WANTED: u32 = 0x28B4;
const MAIN_WAITING: u32 = 0x28B8;
const MAIN_DONE: u32 = 0x28BC;
const RESET: u32 = 0x2C00;
const LEVEL: u32 = 0x2D00;

/// Bits of interrupts.
const DMA_DONE: u16 = 1 << 4;
const BY_PROGRAM: u16 = 1 << 5;
const FIRST_TIMER: u32 = 6;
const EVERY_SAMPLE: u16 = 1 << 10;
const ALL_INTERRUPTS: u16 = 0x7FF;

/// Steps between two looks at the chip if nobody asks: more often if it may interrupt the
/// main processor.
const REST: u64 = 128;
const SHORT_REST: u64 = 8;

/// The time at which a sample begins.
pub fn time_of(sample: u64) -> u64 {
    (u128::from(sample) * u128::from(CLOCK)).div_ceil(SAMPLE_RATE.into()) as u64
}

/// The sample that has begun last.
pub fn sample_at(time: u64) -> u64 {
    (u128::from(time) * u128::from(SAMPLE_RATE) / u128::from(CLOCK)) as u64
}

pub struct SoundRam(pub Box<[u8; SOUND_RAM]>);

impl SoundRam {
    #[inline(always)]
    pub fn word(&self, at: usize) -> u32 {
        let at = at & (SOUND_RAM - 4);
        u32::from_le_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
    }
}

/// Counts up from the sample `since`, and interrupts when it goes from 255 to 0.
#[derive(Clone, Copy, Default)]
struct Timer {
    count: u32,
    /// Samples per step, as a power of two.
    rate: u32,
    since: u64,
}

impl Timer {
    fn count_at(&self, sample: u64) -> u32 {
        let steps = (sample >> self.rate) - (self.since >> self.rate);
        (u64::from(self.count) + steps) as u32 & 0xFF
    }

    fn ends_at(&self) -> u64 {
        ((self.since >> self.rate) + u64::from(256 - self.count)) << self.rate
    }
}

/// Everything but memory and the processor.
pub struct Chip {
    registers: Box<[u16; REGISTERS]>,
    voices: [Voice; VOICES],
    dsp: Dsp,
    pub music: Stream,
    timers: [Timer; 3],
    /// Interrupts that wait, for the own and the main processor.
    own_waiting: u16,
    main_waiting: u16,
    /// Since when the interrupt of every sample is done, for both processors.
    own_sample_done: u64,
    main_sample_done: u64,

    // Not part of a state: it follows from the rest.
    /// Channels have been played up to here.
    played: u64,
    /// Its processor is wanted.
    pub wants_arm: bool,
    /// Timers have changed.
    pub has_new_plan: bool,
    /// For each page of memory, whether a channel or the effects read it, and whether the
    /// effects write to it.
    pages: Box<[u8; SOUND_RAM / PAGE]>,
    has_new_pages: bool,
    mix: Vec<[i32; 2]>,
    /// What the channels give to the effects: all samples of a lane, then the next lane.
    lanes: Vec<i32>,
    /// What was heard since the last picture.
    pub heard: Vec<i16>,
    /// For measuring: tells the time in milliseconds, and what the effects have taken of it.
    pub clock: Option<fn() -> f64>,
    pub effects_time: f64,
}

impl StateItem for Chip {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for register in self.registers.iter_mut() {
            codec.item(register);
        }
        for voice in &mut self.voices {
            codec.item(voice);
        }
        codec.item(&mut self.dsp);
        codec.item(&mut self.music);
        for timer in &mut self.timers {
            codec.item(&mut timer.count);
            codec.item(&mut timer.rate);
            codec.item(&mut timer.since);
            if codec.is_loading() {
                timer.count &= 0xFF;
                timer.rate &= 7;
            }
        }
        codec.item(&mut self.own_waiting);
        codec.item(&mut self.main_waiting);
        codec.item(&mut self.own_sample_done);
        codec.item(&mut self.main_sample_done);
        if codec.is_loading() {
            self.has_new_pages = true;
            self.has_new_plan = false;
            self.heard.clear();
            self.look_at_interrupts();
        }
    }
}

impl Chip {
    fn new() -> Self {
        Self {
            registers: zeroed!(u16, REGISTERS),
            voices: [Voice::default(); VOICES],
            dsp: Dsp::new(),
            music: Stream::new(),
            timers: [Timer::default(); 3],
            own_waiting: 0,
            main_waiting: 0,
            played: 0,
            own_sample_done: 0,
            main_sample_done: 0,
            wants_arm: false,
            has_new_plan: false,
            pages: Box::new([0; SOUND_RAM / PAGE]),
            has_new_pages: false,
            mix: Vec::new(),
            lanes: Vec::new(),
            heard: Vec::new(),
            clock: None,
            effects_time: 0.0,
        }
    }

    fn register(&self, offset: u32) -> u16 {
        self.registers[offset as usize / 4 % REGISTERS]
    }

    fn settings(&self, voice: usize) -> Settings {
        Settings::new(&self.registers[voice * 32..][..18])
    }

    /// Whether a register can change without an interrupt or a write.
    pub fn changes_by_itself(offset: u32) -> bool {
        matches!(
            offset,
            WATCHED_LEVEL
                | WATCHED_POSITION
                | TIMER_A..=TIMER_C
                | OWN_WAITING
                | MAIN_WAITING
                | dsp::MEMORIES..dsp::MEMORIES_END
        )
    }

    fn look_at_interrupts(&mut self) {
        self.wants_arm = self.own_waiting & self.register(OWN_WANTED) != 0;
    }

    /// The most important interrupt that waits for the own processor.
    fn level(&self) -> u32 {
        let waiting = self.own_waiting & self.register(OWN_WANTED);
        (0..11)
            .filter(|i| waiting >> i & 1 != 0)
            .map(|i: u32| {
                // The last ones share a level.
                let bit = |k: u32| u32::from(self.register(LEVELS + 4 * k) >> i.min(7) & 1);
                bit(0) | bit(1) << 1 | bit(2) << 2
            })
            .max()
            .unwrap_or(0)
    }

    fn interrupt(&mut self, which: u16) {
        self.own_waiting |= which;
        self.main_waiting |= which;
        self.look_at_interrupts();
    }

    /// When a timer ends next, or the next sample if somebody wants to know about each.
    fn next_event(&self, sample: u64) -> u64 {
        let wanted = self.register(OWN_WANTED) | self.register(MAIN_WANTED);
        if wanted & EVERY_SAMPLE != 0 {
            return sample + 1;
        }
        let ends = self.timers.iter().map(Timer::ends_at);
        ends.min().unwrap_or(u64::MAX).max(sample + 1)
    }

    /// What happens when a sample begins.
    fn begin_sample(&mut self, sample: u64) {
        for i in 0..3 {
            if self.timers[i].ends_at() <= sample {
                let timer = &mut self.timers[i];
                (timer.count, timer.since) = (0, sample);
                self.interrupt(1 << (FIRST_TIMER + i as u32));
            }
        }
        let wanted = self.register(OWN_WANTED) | self.register(MAIN_WANTED);
        if wanted & EVERY_SAMPLE != 0 {
            self.interrupt(EVERY_SAMPLE);
        }
    }

    pub fn read(&mut self, ram: &mut SoundRam, offset: u32, sample: u64) -> u32 {
        let every_sample = |done: u64| if sample > done { EVERY_SAMPLE } else { 0 };
        let value = match offset {
            // Nothing comes in through the MIDI port, everything has gone out.
            MIDI => 0x0900,
            WATCHED_LEVEL => {
                self.play(ram, sample);
                let watched = self.register(WATCHED);
                let voice = &mut self.voices[usize::from(watched >> 8) % VOICES];
                let ended = u16::from(std::mem::take(&mut voice.has_ended));
                let (phase, level) = if voice.is_on {
                    (u16::from(voice.phase), voice.level)
                } else {
                    (3, 0x3FF)
                };
                let level = if watched >> 14 & 1 != 0 {
                    voice.cutoff
                } else {
                    level
                };
                ended << 15 | phase << 13 | level as u16
            }
            WATCHED_POSITION => {
                self.play(ram, sample);
                let watched = self.register(WATCHED);
                self.voices[usize::from(watched >> 8) % VOICES].position as u16
            }
            TIMER_A..=TIMER_C => {
                let i = (offset - TIMER_A) as usize / 4;
                self.register(offset) & 0x0700 | self.timers[i].count_at(sample) as u16
            }
            OWN_WAITING => self.own_waiting | every_sample(self.own_sample_done),
            MAIN_WAITING => self.main_waiting | every_sample(self.main_sample_done),
            LEVEL => self.level() as u16,
            dsp::MEMORIES..dsp::MEMORIES_END => {
                self.play(ram, sample);
                self.dsp.read(offset)
            }
            _ => self.register(offset),
        };
        value.into()
    }

    /// Writes the bits of a register that `mask` names.
    pub fn write(&mut self, ram: &mut SoundRam, offset: u32, value: u32, mask: u32, sample: u64) {
        let at = offset as usize / 4 % REGISTERS;
        let old = self.registers[at];
        let value = old & !(mask as u16) | (value & mask) as u16;
        match offset {
            0..0x2000 => {
                let (voice, register) = (at / 32, at % 32);
                let is_start = register == 0 && value >> 15 != 0;
                if value == old && !is_start {
                    return;
                }
                self.play(ram, sample);
                self.registers[at] = if register == 0 { value & 0x7FFF } else { value };
                self.has_new_pages |= register < 4;
                if register == 7 && value >> 15 != 0 {
                    self.voices[voice].restart_slow_wave();
                }
                if is_start {
                    self.move_keys(ram);
                }
            }
            RETURNS..=RING => {
                self.play(ram, sample);
                self.registers[at] = value;
                if offset == RING {
                    self.dsp.has_new_program = true;
                    self.has_new_pages = true;
                }
            }
            dsp::FACTORS..dsp::PROGRAM_END => {
                if value != old {
                    self.play(ram, sample);
                    self.registers[at] = value;
                    self.dsp.has_new_program = true;
                    self.has_new_pages = true;
                }
            }
            dsp::MEMORIES..dsp::MEMORIES_END => {
                self.play(ram, sample);
                self.registers[at] = value;
                self.dsp.write(offset, value, self.registers[at & !1]);
            }
            DMA_START => {
                self.registers[at] = value & !1;
                if value & 1 != 0 {
                    self.transfer(ram, sample);
                }
            }
            TIMER_A..=TIMER_C => {
                self.registers[at] = value;
                self.timers[(offset - TIMER_A) as usize / 4] = Timer {
                    count: u32::from(value) & 0xFF,
                    rate: u32::from(value) >> 8 & 7,
                    since: sample,
                };
                self.has_new_plan = true;
            }
            OWN_WANTED | MAIN_WANTED => {
                self.registers[at] = value & ALL_INTERRUPTS;
                self.has_new_plan = true;
                self.look_at_interrupts();
            }
            // Programs can only ask for this one.
            OWN_WAITING => {
                self.own_waiting |= value & BY_PROGRAM;
                self.look_at_interrupts();
            }
            MAIN_WAITING => self.main_waiting |= value & BY_PROGRAM,
            OWN_DONE => {
                self.own_waiting &= !value;
                if value & EVERY_SAMPLE != 0 {
                    self.own_sample_done = sample;
                }
                self.look_at_interrupts();
            }
            MAIN_DONE => {
                self.main_waiting &= !value;
                if value & EVERY_SAMPLE != 0 {
                    self.main_sample_done = sample;
                }
            }
            RESET => {
                self.registers[at] = value;
                self.has_new_plan = true;
            }
            _ => self.registers[at] = value,
        }
    }

    /// Presses and releases the keys of all channels as their registers say. Only a key that
    /// moves does something (figure 4.8 in the manual of the SCSP, the chip before this one).
    fn move_keys(&mut self, ram: &SoundRam) {
        for i in 0..VOICES {
            let is_down = self.registers[i * 32] >> 14 & 1 != 0;
            if is_down == self.voices[i].is_key_down {
                continue;
            }
            self.voices[i].is_key_down = is_down;
            if is_down {
                let settings = self.settings(i);
                self.voices[i].begin(&settings, ram);
                self.has_new_pages = true;
            } else if self.voices[i].is_on {
                self.voices[i].release();
            }
        }
    }

    /// The chip copies between its memory and its registers.
    fn transfer(&mut self, ram: &mut SoundRam, sample: u64) {
        let [upper, lower, target, control] =
            [0x2880, 0x2884, 0x2888, DMA_START].map(|offset| u32::from(self.register(offset)));
        let mut place = (upper >> 9 & 0x7F) << 16 | lower & 0xFFFC;
        let mut offset = target & 0x7FFC;
        for _ in 0..(control & 0x7FFC) / 4 {
            let at = place as usize & (SOUND_RAM - 4);
            let is_from_registers = control >> 15 != 0;
            let value = match (target >> 15 != 0, is_from_registers) {
                (true, _) => 0,
                (_, true) => self.read(ram, offset, sample),
                (_, false) => {
                    self.before_load(ram, at, sample);
                    ram.word(at)
                }
            };
            if is_from_registers {
                self.before_store(ram, at, sample);
                ram.0[at..at + 4].copy_from_slice(&value.to_le_bytes());
            } else if offset != DMA_START {
                self.write(ram, offset, value, 0xFFFF, sample);
            }
            place = place.wrapping_add(4);
            offset = (offset + 4) & 0x7FFC;
        }
        self.interrupt(DMA_DONE);
    }

    /// Memory is about to change: whatever plays it has to come first.
    #[inline(always)]
    pub fn before_store(&mut self, ram: &mut SoundRam, place: usize, sample: u64) {
        if self.has_new_pages {
            self.find_pages();
        }
        if self.pages[place / PAGE] & READ != 0 {
            self.play(ram, sample);
        }
    }

    /// Somebody looks at memory: whatever the effects write there has to come first. True if
    /// they do, so that it may be something else next time.
    ///
    /// Nobody does this for the instructions of the chip's own processor and for the sounds
    /// that channels play. A program that lets effects write these hears an older one.
    #[inline(always)]
    pub fn before_load(&mut self, ram: &mut SoundRam, place: usize, sample: u64) -> bool {
        if self.has_new_pages {
            self.find_pages();
        }
        let is_written = self.pages[place / PAGE] & WRITTEN != 0;
        if is_written {
            self.play(ram, sample);
        }
        is_written
    }

    #[inline(never)]
    fn find_pages(&mut self) {
        self.has_new_pages = false;
        self.pages.fill(0);
        for i in 0..VOICES {
            if self.voices[i].is_on {
                let bytes = self.settings(i).bytes();
                for page in bytes.start / PAGE..=(bytes.end - 1) / PAGE {
                    self.pages[page % (SOUND_RAM / PAGE)] = READ;
                }
            }
        }
        self.prepare_effects();
        let uses = &self.dsp.uses;
        for page in uses.start / PAGE..uses.end.div_ceil(PAGE) {
            self.pages[page % (SOUND_RAM / PAGE)] |= if self.dsp.writes {
                READ | WRITTEN
            } else {
                READ
            };
        }
    }

    pub fn stop_music(&mut self) {
        self.music.stop();
        self.dsp.silence_disc();
    }

    /// Music goes to the effects, and past them. Mixes the last `count` samples.
    #[inline(never)]
    fn play_music(&mut self, count: usize) {
        let first = self.played - count as u64;
        let has_effects = !self.dsp.is_idle();
        for side in 0..FROM_DISC {
            let setting = u32::from(self.register(DISC_RETURNS + 4 * side as u32));
            let [left, right] = pan_gains(setting >> 8, setting);
            for (number, sum) in (first..).zip(&mut self.mix) {
                let sample = i32::from(self.music.at(number)[side]);
                sum[0] += (sample * left) >> 16;
                sum[1] += (sample * right) >> 16;
            }
            if has_effects {
                // As wide as what the channels give.
                let samples = (first..first + count as u64)
                    .map(|number| i32::from(self.music.at(number)[side]) << 4);
                self.lanes.extend(samples);
            }
        }
    }

    fn prepare_effects(&mut self) {
        if self.dsp.has_new_program {
            let ring = self.register(RING);
            self.dsp.prepare(&self.registers[..], ring);
        }
    }

    /// Plays all channels and the effects up to a sample.
    fn play(&mut self, ram: &mut SoundRam, sample: u64) {
        let count = sample.saturating_sub(self.played) as usize;
        if count == 0 {
            return;
        }
        self.played = sample;
        self.mix.clear();
        self.mix.resize(count, [0; 2]);
        self.prepare_effects();
        let has_effects = !self.dsp.is_idle();
        if has_effects {
            self.lanes.clear();
            self.lanes.resize(count * LANES, 0);
        }
        if self.music.is_on {
            self.play_music(count);
        }
        for i in 0..VOICES {
            if self.voices[i].is_on {
                let settings = self.settings(i);
                let (number, gain) = settings.lane;
                let lane = if has_effects && gain != 0 {
                    let samples = &mut self.lanes[number * count..][..count];
                    Some(Lane { samples, gain })
                } else {
                    None
                };
                self.voices[i].play(&settings, ram, &mut self.mix, lane);
            }
        }
        if has_effects {
            let time = |clock: Option<fn() -> f64>| clock.map_or(0.0, |clock| clock());
            let start = time(self.clock);
            self.play_effects(ram);
            self.effects_time += time(self.clock) - start;
        }
        let master = self.register(MASTER);
        let volume = send_gain(u32::from(master));
        let is_mono = master >> 15 != 0;
        for &[left, right] in &self.mix {
            let [left, right] = if is_mono {
                [(left + right) / 2; 2]
            } else {
                [left, right]
            };
            let end = |sum: i32| {
                let sum = (i64::from(sum) * i64::from(volume)) >> 16;
                sum.clamp(-0x8000, 0x7FFF) as i16
            };
            self.heard.extend([end(left), end(right)]);
        }
    }
}

/// Bits of [`Chip::pages`].
const READ: u8 = 1;
const WRITTEN: u8 = 2;

impl Chip {
    fn play_effects(&mut self, ram: &mut SoundRam) {
        let mut returns = [(0, [0; 2]); LANES];
        let mut used = 0;
        for i in 0..LANES {
            let setting = u32::from(self.register(RETURNS + 4 * i as u32));
            let gains = pan_gains(setting >> 8, setting);
            if gains != [0; 2] {
                returns[used] = (i, gains);
                used += 1;
            }
        }
        self.dsp
            .run(&self.lanes, &returns[..used], &mut self.mix, ram);
    }
}

pub struct Aica {
    pub ram: SoundRam,
    pub chip: Chip,
    pub arm: Arm,
    /// The chip has lived up to here. Not part of a state.
    sample: u64,
    calendar: u32,
    calendar_since: u64,
}

impl StateItem for Aica {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(&mut self.ram.0[..]);
        codec.item(&mut self.chip);
        codec.item(&mut self.arm);
        codec.item(&mut self.calendar);
        codec.item(&mut self.calendar_since);
    }
}

impl Aica {
    pub fn new() -> Self {
        let mut chip = Chip::new();
        // Its processor waits for a program.
        chip.registers[RESET as usize / 4] = 1;
        Self {
            ram: SoundRam(zeroed!(u8, SOUND_RAM)),
            chip,
            arm: Arm::new(),
            sample: 0,
            calendar: FIRST_DAY,
            calendar_since: 0,
        }
    }

    /// Brings the chip to this time.
    pub fn catch_up(&mut self, now: u64) {
        let target = sample_at(now);
        while self.sample < target {
            let end = self.chip.next_event(self.sample).min(target);
            self.sample = if self.chip.register(RESET) & 1 == 0 {
                self.arm
                    .run(&mut self.chip, &mut self.ram, self.sample, end)
            } else {
                end
            };
            self.chip.begin_sample(self.sample);
        }
    }

    /// A state is made at the end of a picture, when the chip has come to its time and has
    /// played everything. So it does not say where the chip is.
    pub fn after_loading(&mut self, now: u64) {
        self.sample = sample_at(now);
        self.arm.mend();
        let chip = &mut self.chip;
        chip.played = self.sample;
        for since in [&mut chip.own_sample_done, &mut chip.main_sample_done]
            .into_iter()
            .chain(chip.timers.iter_mut().map(|timer| &mut timer.since))
        {
            *since = (*since).min(self.sample);
        }
    }

    /// The same, with all its sound.
    pub fn finish(&mut self, now: u64) {
        self.catch_up(now);
        self.chip.play(&mut self.ram, self.sample);
    }

    pub fn read(&mut self, offset: u32, now: u64) -> u32 {
        self.catch_up(now);
        let word = self.chip.read(&mut self.ram, offset & !3, self.sample);
        word >> (8 * (offset & 3))
    }

    pub fn write(&mut self, offset: u32, size: u32, value: u32, now: u64) {
        self.catch_up(now);
        let shift = 8 * (offset & 3);
        let offset = offset & !3;
        let mask = u32::MAX >> (32 - 8 * size.clamp(1, 4)) << shift;
        let was_off = self.chip.register(RESET) & 1 != 0;
        self.chip
            .write(&mut self.ram, offset, value << shift, mask, self.sample);
        self.chip.has_new_plan = false;
        if was_off && self.chip.register(RESET) & 1 == 0 {
            self.arm = Arm::new();
        }
    }

    /// Of the calendar, since 1950.
    pub fn seconds(&self, now: u64) -> u32 {
        let passed = now.saturating_sub(self.calendar_since) / CLOCK;
        self.calendar.wrapping_add(passed as u32)
    }

    /// Seconds since 1970, as a clock on the wall shows them.
    pub fn set_date(&mut self, seconds: i64, now: u64) {
        /// The calendar begins in 1950.
        const TWENTY_YEARS: i64 = 631_152_000;
        self.set_calendar((seconds + TWENTY_YEARS) as u32, now);
    }

    /// Seconds since 1950.
    pub fn set_calendar(&mut self, seconds: u32, now: u64) {
        self.calendar = seconds;
        self.calendar_since = now;
    }

    pub fn read_calendar(&mut self, offset: u32, now: u64) -> u32 {
        match offset & 12 {
            0 => self.seconds(now) >> 16,
            4 => self.seconds(now) & 0xFFFF,
            _ => 0,
        }
    }

    pub fn write_calendar(&mut self, offset: u32, value: u32, now: u64) {
        let seconds = self.seconds(now);
        self.calendar = match offset & 12 {
            0 => value << 16 | seconds & 0xFFFF,
            4 => seconds & 0xFFFF_0000 | value & 0xFFFF,
            _ => return,
        };
        self.calendar_since = now;
    }

    pub fn read_memory(&mut self, place: u32, size: u32, now: u64) -> u32 {
        self.catch_up(now);
        let at = place as usize % SOUND_RAM;
        self.chip.before_load(&mut self.ram, at, self.sample);
        (0..size as usize).fold(0, |value, i| {
            value | u32::from(self.ram.0[(place as usize + i) % SOUND_RAM]) << (8 * i)
        })
    }

    pub fn write_memory(&mut self, place: u32, size: u32, value: u32, now: u64) {
        self.catch_up(now);
        for i in 0..size as usize {
            let at = (place as usize + i) % SOUND_RAM;
            self.chip.before_store(&mut self.ram, at, self.sample);
            self.ram.0[at] = (value >> (8 * i)) as u8;
        }
    }
}

/// The sound chip's bit among the interrupts from outside.
const EXTERNAL: u32 = 1 << 1;

impl Bus {
    /// The chip may want something from the main processor.
    pub fn after_sound(&mut self) {
        let chip = &self.aica.chip;
        let wants = chip.main_waiting & chip.register(MAIN_WANTED) != 0;
        let was_wanted = self.asic.external & EXTERNAL != 0;
        if wants != was_wanted {
            self.asic.external ^= EXTERNAL;
            self.look_now();
        }
    }

    /// Looks at the chip, and plans when to do so again.
    pub fn sound_event(&mut self, time: u64) {
        self.aica.catch_up(time);
        self.after_sound();
        let is_wanted = self.aica.chip.register(MAIN_WANTED) != 0;
        let rest = if is_wanted { SHORT_REST } else { REST };
        // At the same samples, whoever else has looked in between.
        let sample = (sample_at(time) / rest + 1) * rest;
        self.schedule(Event::Sound, time_of(sample));
    }
}

#[cfg(test)]
#[path = "sound_tests.rs"]
pub mod tests;
