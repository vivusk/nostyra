//! The sound processor: its registers, its memory, and how voices, disc and reverb come
//! together. It works out samples when somebody wants to know: the program, an interrupt
//! that may come, or the end of the picture.

use nostyra_core_kit::state_fields;

use crate::cd_audio::CdAudio;
use crate::console::Console;
use crate::dma::{channel, NEVER};
use crate::envelope::{scale, Volume};
use crate::interrupts::line;
use crate::memory::zeroed;
use crate::reverb::Reverb;
use crate::voice::{SoundRam, Voice, BATCH, SOUND_RAM};

/// Processor cycles per sample.
pub const SAMPLE_TIME: u64 = 768;
/// While an interrupt may come, somebody looks after this many samples.
const WATCH: u64 = 8;
/// Processor cycles until a halfword that the program wrote is in memory.
const WRITE_TIME: u64 = 32;
const VOICES: usize = 24;
const FIFO: usize = 32;
/// Samples in each of the four parts of memory that record what is played.
const RECORD: u32 = 0x200;

mod control {
    pub const CD_AUDIO: u16 = 1;
    pub const CD_REVERB: u16 = 1 << 2;
    pub const INTERRUPT: u16 = 1 << 6;
    pub const REVERB: u16 = 1 << 7;
    pub const HEARD: u16 = 1 << 14;
    pub const ENABLED: u16 = 1 << 15;
}

/// What the program does with sound memory, bits 4 and 5 of the control register.
mod transfer {
    pub const WRITE: u16 = 1;
    pub const DMA_WRITE: u16 = 2;
    pub const DMA_READ: u16 = 3;
}

/// Registers by their number, from 0x1F801C00 on.
mod register {
    pub const MAIN_VOLUME: usize = 0xC0;
    pub const REVERB_VOLUME: usize = 0xC2;
    pub const KEY_ON: usize = 0xC4;
    pub const KEY_OFF: usize = 0xC6;
    pub const BENT: usize = 0xC8;
    pub const NOISE: usize = 0xCA;
    pub const REVERB: usize = 0xCC;
    pub const ENDED: usize = 0xCE;
    pub const REVERB_START: usize = 0xD1;
    pub const WATCHED: usize = 0xD2;
    pub const TRANSFER_START: usize = 0xD3;
    pub const DATA: usize = 0xD4;
    pub const CONTROL: usize = 0xD5;
    pub const MEMORY_KIND: usize = 0xD6;
    pub const STATUS: usize = 0xD7;
    pub const CD_VOLUME: usize = 0xD8;
    pub const MAIN_VOLUME_NOW: usize = 0xDC;
    pub const REVERB_SETTINGS: usize = 0xE0;
    pub const VOLUMES_NOW: usize = 0x100;
}

pub struct Spu {
    pub ram: Box<[u16; SOUND_RAM]>,
    /// As they were written. Those that change by themselves are elsewhere.
    registers: [u16; 0x200],
    voices: [Voice; VOICES],
    main_volume: [Volume; 2],
    pub reverb: Reverb,
    pub cd: CdAudio,
    /// Voices that start or end with the next sample.
    starting: u32,
    ending: u32,
    /// Voices that came to the end of their samples.
    ended: u32,
    noise: i16,
    noise_timer: i32,
    /// Where data goes to or comes from, as halfwords.
    transfer: u32,
    fifo: [u16; FIFO],
    fifo_count: u8,
    busy_until: u64,
    has_interrupt: bool,
    /// When the next sample is due.
    next_sample: u64,
}
state_fields!(Spu:
    registers, voices, main_volume, reverb, cd, starting, ending, ended, noise, noise_timer,
    transfer, fifo, fifo_count, busy_until, has_interrupt, next_sample,
);

fn clamp(value: i32) -> i16 {
    value.clamp(-0x8000, 0x7FFF) as i16
}

impl Spu {
    /// As the BIOS leaves it: ready to play songs.
    pub fn new() -> Self {
        let mut spu = Self {
            ram: zeroed(),
            registers: [0; 0x200],
            voices: std::array::from_fn(|_| Voice::new()),
            main_volume: [Volume::default(); 2],
            reverb: Reverb::new(),
            cd: CdAudio::new(),
            starting: 0,
            ending: 0,
            ended: 0,
            noise: 0,
            noise_timer: 0,
            transfer: 0,
            fifo: [0; FIFO],
            fifo_count: 0,
            busy_until: 0,
            has_interrupt: false,
            next_sample: 0,
        };
        for side in 0..2 {
            spu.main_volume[side].write(0x3FFF);
            spu.registers[register::CD_VOLUME + side] = 0x7FFF;
        }
        spu.registers[register::MEMORY_KIND] = 4;
        spu.registers[register::CONTROL] = control::ENABLED | control::HEARD | control::CD_AUDIO;
        spu
    }

    fn control(&self) -> u16 {
        self.registers[register::CONTROL]
    }

    fn mode(&self) -> u16 {
        self.control() >> 4 & 3
    }

    fn both(&self, register: usize) -> u32 {
        u32::from(self.registers[register]) | u32::from(self.registers[register + 1]) << 16
    }

    /// Whether touching the watched place raises an interrupt.
    fn watches(&self) -> bool {
        const NEEDED: u16 = control::ENABLED | control::INTERRUPT;
        self.control() & NEEDED == NEEDED && !self.has_interrupt
    }

    /// Whether memory is set up in a way that lets the recording raise interrupts.
    fn is_recorded(&self) -> bool {
        self.registers[register::MEMORY_KIND] & 0xC != 0
    }

    /// When somebody has to look for an interrupt.
    pub fn next(&self) -> u64 {
        if self.watches() {
            self.next_sample + (WATCH - 1) * SAMPLE_TIME
        } else {
            NEVER
        }
    }

    pub fn is_ready_for_dma(&self, writes: bool) -> bool {
        self.mode()
            == if writes {
                transfer::DMA_WRITE
            } else {
                transfer::DMA_READ
            }
    }

    /// Plays everything that is due. Samples go to `audio`, if somebody listens.
    pub fn run(&mut self, now: u64, mut audio: Option<&mut Vec<i16>>) {
        while self.next_sample <= now {
            let count = ((now - self.next_sample) / SAMPLE_TIME + 1).min(BATCH as u64) as usize;
            let output = self.run_batch(count);
            if let Some(audio) = &mut audio {
                audio.extend(output[..count].iter().flatten());
            }
            self.next_sample += count as u64 * SAMPLE_TIME;
        }
    }

    fn run_batch(&mut self, count: usize) -> [[i16; 2]; BATCH] {
        let first = (self.next_sample / SAMPLE_TIME) as u32;
        let control = self.control();
        let is_recorded = self.is_recorded();
        let [bent, noisy, echoing] =
            [register::BENT, register::NOISE, register::REVERB].map(|r| self.both(r));
        let mut ram = SoundRam {
            watched: self
                .watches()
                .then_some(u32::from(self.registers[register::WATCHED]) * 4),
            data: &mut self.ram,
            was_touched: false,
        };
        let noise = make_noise(&mut self.noise, &mut self.noise_timer, control, count);
        // What reaches the speakers and the reverb, left and right.
        let mut direct = [[0_i32; BATCH]; 2];
        let mut echoes = [[0_i32; BATCH]; 2];
        let is_heard = control & control::ENABLED != 0 && control & control::HEARD != 0;
        let mut played = [0; BATCH];
        let mut was_off = true;
        for (n, voice) in self.voices.iter_mut().enumerate() {
            let bit = 1 << n;
            if self.ending & bit != 0 {
                voice.key_off();
            }
            if self.starting & bit != 0 {
                self.ended &= !bit;
                voice.key_on(&mut ram);
            }
            // Bending with silence changes nothing.
            let bender = (bent & bit != 0 && n > 0 && !was_off).then_some(played);
            was_off = voice.is_off();
            let is_over = if was_off && bender.is_none() {
                played = [0; BATCH];
                voice.pass(count, &mut ram)
            } else {
                let noise = (noisy & bit != 0).then_some(&noise);
                voice.play(&mut played[..count], bender.as_ref(), noise, &mut ram)
            };
            if is_over {
                self.ended |= bit;
            }
            if n == 1 || n == 3 {
                let part = if n == 1 { 2 } else { 3 };
                record(&mut ram, part, first, &played[..count], is_recorded);
            }
            for (side, volume) in voice.volume.iter_mut().enumerate() {
                if was_off {
                    volume.run(count, |_, _| {});
                    continue;
                }
                let (direct, echoes) = (&mut direct[side], &mut echoes[side]);
                let is_echoing = echoing & bit != 0;
                volume.run(count, |i, volume| {
                    let sample = scale(played[i % BATCH].into(), volume);
                    direct[i % BATCH] += sample;
                    if is_echoing {
                        echoes[i % BATCH] += sample;
                    }
                });
            }
        }
        (self.starting, self.ending) = (0, 0);
        if !is_heard {
            direct = [[0; BATCH]; 2];
            echoes = [[0; BATCH]; 2];
        }

        let [mut left, mut right] = [[0; BATCH]; 2];
        for (left, right) in left.iter_mut().zip(&mut right).take(count) {
            [*left, *right] = self.cd.next();
        }
        for (side, song) in [left, right].iter().enumerate() {
            record(&mut ram, side as u32, first, &song[..count], is_recorded);
            let volume = i32::from(self.registers[register::CD_VOLUME + side] as i16);
            for i in 0..count {
                let sample = scale(song[i].into(), volume);
                if control & control::CD_AUDIO != 0 {
                    direct[side][i] += sample;
                    if control & control::CD_REVERB != 0 {
                        echoes[side][i] += sample;
                    }
                }
            }
        }
        let (is_odd, writes) = (first & 1 != 0, control & control::REVERB != 0);
        self.reverb
            .run(count, is_odd, writes, &echoes, &mut direct, &mut ram);
        self.has_interrupt |= ram.was_touched;

        let mut output = [[0; 2]; BATCH];
        for (side, volume) in self.main_volume.iter_mut().enumerate() {
            volume.run(count, |i, volume| {
                let sample = i32::from(clamp(direct[side][i % BATCH]));
                output[i % BATCH][side] = clamp(scale(sample, volume));
            });
        }
        output
    }

    fn read(&self, register: usize, now: u64) -> u16 {
        match register {
            0..0xC0 => {
                let voice = &self.voices[register / 8];
                match register % 8 {
                    6 => voice.envelope.level as u16,
                    7 => voice.repeat,
                    _ => self.registers[register],
                }
            }
            register::ENDED => self.ended as u16,
            0xCF => (self.ended >> 16) as u16,
            register::STATUS => self.status(now),
            0xDC | 0xDD => {
                self.main_volume[register - register::MAIN_VOLUME_NOW]
                    .now
                    .level as u16
            }
            register::VOLUMES_NOW..0x130 => {
                self.voices[(register - 0x100) / 2].volume[register % 2]
                    .now
                    .level as u16
            }
            _ => self.registers[register],
        }
    }

    fn status(&self, now: u64) -> u16 {
        let control = self.control();
        let mode = self.mode();
        let place = (self.next_sample / SAMPLE_TIME) as u32 % RECORD;
        control & 0x3F
            | u16::from(self.has_interrupt) << 6
            | (control >> 5 & 1) << 7
            | u16::from(mode == transfer::DMA_WRITE) << 8
            | u16::from(mode == transfer::DMA_READ) << 9
            | u16::from(now < self.busy_until) << 10
            | u16::from(self.is_recorded() && place >= RECORD / 2) << 11
    }

    /// Everything before `now` has been played.
    fn write(&mut self, register: usize, value: u16, now: u64) {
        let was = std::mem::replace(&mut self.registers[register], value);
        match register {
            0..0xC0 => {
                let voice = &mut self.voices[register / 8];
                match register % 8 {
                    side @ 0..2 => voice.volume[side].write(value),
                    2 => voice.pitch = value,
                    3 => voice.start = value,
                    n @ 4..6 => voice.rates[n - 4] = value,
                    6 if !voice.is_off() => voice.envelope.level = value as i16,
                    7 => voice.repeat = value,
                    _ => {}
                }
            }
            0xC0 | 0xC1 => self.main_volume[register - register::MAIN_VOLUME].write(value),
            0xC2 | 0xC3 => {
                self.reverb.volume[register - register::REVERB_VOLUME] = value as i16;
            }
            0xC4 | 0xC5 => self.starting |= half(register - register::KEY_ON, value),
            0xC6 | 0xC7 => self.ending |= half(register - register::KEY_OFF, value),
            register::REVERB_START => self.reverb.set_start(value),
            register::TRANSFER_START => self.transfer = u32::from(value) * 4,
            register::DATA => {
                self.push(value);
                if self.mode() == transfer::WRITE {
                    self.flush();
                }
            }
            register::CONTROL => {
                if value & control::INTERRUPT == 0 {
                    self.has_interrupt = false;
                }
                if was & control::ENABLED != 0 && value & control::ENABLED == 0 {
                    self.voices.iter_mut().for_each(Voice::silence);
                }
                if self.mode() == transfer::WRITE {
                    self.busy_until = now + u64::from(self.fifo_count) * WRITE_TIME;
                    self.flush();
                }
            }
            register::REVERB_SETTINGS..0x100 => {
                self.reverb.registers[register - register::REVERB_SETTINGS] = value;
            }
            _ => {}
        }
    }

    /// Takes a halfword on its way to memory.
    fn push(&mut self, value: u16) {
        if let Some(slot) = self.fifo.get_mut(usize::from(self.fifo_count)) {
            *slot = value;
            self.fifo_count += 1;
        }
    }

    /// Which of the last halfwords ends up in place `i`. With settings for other memory than
    /// there is, some are lost.
    fn source(&self, i: usize, last: usize) -> usize {
        match self.registers[register::MEMORY_KIND] >> 1 & 7 {
            2 => i,
            3 => i & !1,
            4 => i & !3,
            5 => i | 7,
            _ => last,
        }
        .min(last)
    }

    /// Moves what waits into memory.
    fn flush(&mut self) {
        let count = usize::from(self.fifo_count).min(FIFO);
        self.touch(count);
        for i in 0..count {
            self.ram[self.transfer as usize % SOUND_RAM] = self.fifo[self.source(i, count - 1)];
            self.transfer = (self.transfer + 1) % SOUND_RAM as u32;
        }
        self.fifo_count = 0;
    }

    /// The program's own transfers count for the interrupt, too.
    fn touch(&mut self, count: usize) {
        let watched = u32::from(self.registers[register::WATCHED]) * 4;
        if self.watches() && watched.wrapping_sub(self.transfer) < count as u32 {
            self.has_interrupt = true;
        }
    }

    fn dma_write(&mut self, word: u32) {
        self.push(word as u16);
        self.push((word >> 16) as u16);
        if usize::from(self.fifo_count) == FIFO {
            self.flush();
        }
    }

    fn dma_read(&mut self) -> u32 {
        self.touch(2);
        let mut next = || {
            let group = self.transfer as usize & !7;
            let at = group + self.source(self.transfer as usize & 7, 7);
            self.transfer = (self.transfer + 1) % SOUND_RAM as u32;
            u32::from(self.ram[at % SOUND_RAM])
        };
        next() | next() << 16
    }

    /// The end of a DMA block: nothing stays behind.
    fn end_dma(&mut self) {
        if self.fifo_count > 0 {
            self.flush();
        }
    }

    /// Brings values of a damaged state back into reach. No event lags further behind than
    /// `earliest`.
    pub fn repair(&mut self, clock: u64, earliest: u64) {
        self.voices.iter_mut().for_each(Voice::repair);
        self.reverb.repair();
        self.cd.repair();
        self.transfer %= SOUND_RAM as u32;
        self.fifo_count = self.fifo_count.min(FIFO as u8);
        self.noise_timer = self.noise_timer.clamp(-0x4_0000, 0x4_0000);
        self.busy_until = self.busy_until.min(clock + FIFO as u64 * WRITE_TIME);
        let latest = clock + SAMPLE_TIME;
        self.next_sample = self.next_sample.clamp(earliest, latest) / SAMPLE_TIME * SAMPLE_TIME;
    }
}

/// The bits of a pair of registers.
fn half(which: usize, value: u16) -> u32 {
    u32::from(value) << (16 * which) & 0xFF_FFFF
}

/// Notes down what is played, in one of the four parts of memory for that.
fn record(ram: &mut SoundRam<'_>, part: u32, first: u32, samples: &[i16], interrupts: bool) {
    for (i, &sample) in samples.iter().enumerate() {
        let at = part * RECORD + (first + i as u32) % RECORD;
        if interrupts {
            ram.touch(at, 1);
        }
        ram.data[at as usize % SOUND_RAM] = sample as u16;
    }
}

/// The noise that all voices share.
fn make_noise(level: &mut i16, timer: &mut i32, control: u16, count: usize) -> [i16; BATCH] {
    let step = 4 + i32::from(control >> 8 & 3);
    let period = 0x2_0000 >> (control >> 10 & 15);
    let mut noise = [0; BATCH];
    for sample in &mut noise[..count] {
        *timer -= step;
        if *timer < 0 {
            let bits = *level as u16;
            let parity = (bits >> 15 ^ bits >> 12 ^ bits >> 11 ^ bits >> 10 ^ 1) & 1;
            *level = (bits << 1 | parity) as i16;
            *timer += period;
            if *timer < 0 {
                *timer += period;
            }
        }
        *sample = *level;
    }
    noise
}

impl Console {
    /// Plays everything up to `now`.
    pub(crate) fn run_spu(&mut self, now: u64) {
        let had_interrupt = self.spu.has_interrupt;
        let audio = self.is_audible.then_some(&mut self.audio);
        self.spu.run(now, audio);
        self.tell_of_spu(had_interrupt);
    }

    fn tell_of_spu(&mut self, had_interrupt: bool) {
        if !had_interrupt && self.spu.has_interrupt {
            self.interrupts.request(line::SPU);
        }
    }

    pub(crate) fn read_spu(&mut self, address: u32, bytes: u32, now: u64) -> u32 {
        self.run_spu(now);
        self.schedule();
        let register = (address as usize & 0x3FE) >> 1;
        let low = u32::from(self.spu.read(register, now));
        match bytes {
            1 => low >> (8 * (address & 1)),
            2 => low,
            _ => low | u32::from(self.spu.read((register + 1) & 0x1FF, now)) << 16,
        }
    }

    /// A single byte goes with the one beside it, or nowhere.
    pub(crate) fn write_spu(&mut self, address: u32, value: u32, bytes: u32, now: u64) {
        if address & 1 != 0 {
            return;
        }
        self.run_spu(now);
        let had_interrupt = self.spu.has_interrupt;
        let register = (address as usize & 0x3FE) >> 1;
        self.spu.write(register, value as u16, now);
        if bytes == 4 {
            self.spu
                .write((register + 1) & 0x1FF, (value >> 16) as u16, now);
        }
        self.tell_of_spu(had_interrupt);
        if self.dma.channels[channel::SPU].due == NEVER {
            self.serve_dma(channel::SPU, now);
        }
    }

    /// Moves words from RAM to sound memory or back.
    pub(crate) fn move_sound(&mut self, address: u32, words: u32, step: u32, writes: bool) {
        let had_interrupt = self.spu.has_interrupt;
        let mut address = address;
        for _ in 0..words {
            if writes {
                self.spu.dma_write(self.memory.word(address));
            } else {
                let word = self.spu.dma_read();
                self.poke_word(address, word);
            }
            address = address.wrapping_add(step);
        }
        self.spu.end_dma();
        self.tell_of_spu(had_interrupt);
    }
}
