//! The sound chip: two halves with 24 voices each, a reverb each, and 2 MB of memory
//! between them. The first half's sound goes into the second one, whose sound is heard.
//! Samples are worked out when somebody wants to know: a program, an interrupt that may
//! come, a stream that needs more, or the end of the field.
//!
//! The registers are those of ps2sdk's `libsd` (`spu2regs.h`), the streams and their
//! places in memory those of ps2tek ("SPU2 AutoDMA"). Left out, as no public document tells
//! of it for this chip: the areas where it keeps what it played last. The voices that came to
//! their end can only be read, as on the first PlayStation.

mod envelope;
mod reverb;
mod stream;
mod tables;
#[cfg(test)]
mod tests;
mod voice;

use super::{Due, Side};
use envelope::{scale, Volume};
use reverb::Reverb;
use stream::Stream;
use voice::{SoundRam, Voice, BATCH, SOUND_RAM};

/// Cycles for a pair of samples at 48 kHz.
const SAMPLE: u64 = 768;
const VOICES: usize = 24;
/// The interrupt line.
const LINE: u32 = 9;
/// While an interrupt may come, somebody looks after this many samples.
const WATCH: u64 = 16;
/// Numbers kept for whoever listens, if nobody takes them: a second and a half.
const KEPT: usize = 48_000 * 3;

/// Registers of a half.
mod register {
    pub const BENT: usize = 0x180;
    pub const NOISE: usize = 0x184;
    /// Which voices are heard, and which echo: left, then right.
    pub const HEARD: usize = 0x188;
    pub const MIXER: usize = 0x198;
    pub const ATTRIBUTES: usize = 0x19A;
    pub const WATCHED: usize = 0x19C;
    pub const KEY_ON: usize = 0x1A0;
    pub const KEY_OFF: usize = 0x1A4;
    pub const PLACE: usize = 0x1A8;
    pub const DATA: usize = 0x1AC;
    pub const STREAM: usize = 0x1B0;
    pub const ADDRESSES: usize = 0x1C0;
    pub const REVERB_START: usize = 0x2E0;
    pub const REVERB_PLACES: usize = 0x2E4;
    pub const REVERB_END: usize = 0x33C;
    pub const ENDED: usize = 0x340;
    pub const STATUS: usize = 0x344;
    /// Those of the second half are 0x28 behind those of the first.
    pub const VOLUMES: usize = 0x760;
    pub const VOLUMES_END: usize = VOLUMES + 0x50;
    /// Which halves raised an interrupt.
    pub const INTERRUPTS: usize = 0x7C2;
}

/// `libsd` waits for all of them to be clear after a reset, and for the first one before it
/// calls a transfer done.
mod status {
    pub const READY: u16 = 1 << 7;
    pub const BUSY: u16 = 1 << 10;
}

mod attribute {
    /// Data comes or goes by DMA.
    pub const DMA: u16 = 1 << 5;
    pub const INTERRUPT: u16 = 1 << 6;
    pub const REVERB: u16 = 1 << 7;
    /// The chip runs, and its voices are heard: both have to be set. The streams do not care
    /// (psx-spx, "SPU Control Register"; both games set one after the other).
    pub const HEARD: u16 = 3 << 14;
}

/// Bits of the mixer, for the left side; the right one's are below. `libsd` sets 0xFF0 for
/// the half that nothing goes into and 0xFFC for the other, and takes 0xC0 away when a
/// stream ends.
mod mixer {
    pub const VOICES: u16 = 1 << 11;
    pub const VOICES_ECHO: u16 = 1 << 9;
    pub const STREAM: u16 = 1 << 7;
    pub const STREAM_ECHO: u16 = 1 << 5;
    pub const OTHER: u16 = 1 << 3;
    pub const OTHER_ECHO: u16 = 1 << 1;
}

#[derive(Clone, PartialEq, Debug)]
struct Half {
    voices: Vec<Voice>,
    /// Main, reverb, the other half, stream; left and right each.
    main: [Volume; 2],
    volumes: [i16; 6],
    reverb: Reverb,
    stream: Stream,
    /// Voices that start or end with the next sample.
    starting: u32,
    ending: u32,
    /// Voices that came to the end of their samples.
    ended: u32,
    noise: i16,
    noise_timer: i32,
    /// Where the next data goes or comes from, in halfwords.
    place: usize,
    has_interrupt: bool,
}

kept!(Half {
    voices,
    main,
    volumes,
    reverb,
    stream,
    starting,
    ending,
    ended,
    noise,
    noise_timer,
    place,
    has_interrupt
});

impl Half {
    fn is_possible(&self) -> bool {
        self.voices.len() == VOICES
            && self.voices.iter().all(Voice::is_possible)
            && self.reverb.is_possible()
            && self.place < SOUND_RAM
            && self.stream.is_possible()
    }
}

impl Default for Half {
    fn default() -> Self {
        Self {
            voices: vec![Voice::new(); VOICES],
            main: Default::default(),
            volumes: [0; 6],
            reverb: Reverb::new(),
            stream: Stream::default(),
            starting: 0,
            ending: 0,
            ended: 0,
            noise: 0,
            noise_timer: 0,
            place: 0,
            has_interrupt: false,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Sound {
    /// As they were written. Those that change by themselves are elsewhere.
    registers: Vec<u16>,
    memory: Vec<u16>,
    halves: [Half; 2],
    /// Samples played so far.
    played: u64,
    /// Somebody has touched the chip.
    awake: bool,
    /// What was played, left and right by turns, for whoever listens.
    pub heard: Vec<i16>,
}

kept!(Sound { registers, memory, halves, played, awake } but heard);

impl Default for Sound {
    fn default() -> Self {
        Self {
            registers: vec![0; 0x400],
            memory: vec![0; SOUND_RAM],
            halves: Default::default(),
            played: 0,
            awake: false,
            heard: Vec::new(),
        }
    }
}

fn clamp(value: i32) -> i16 {
    value.clamp(-0x8000, 0x7FFF) as i16
}

type Sides = [[i32; BATCH]; 2];

impl Sound {
    /// Whether this may have come out of a program: see `state`.
    pub fn is_possible(&self, time: u64) -> bool {
        let is_near = (self.played * SAMPLE).abs_diff(time) <= 1 << 24;
        self.registers.len() == 0x400
            && self.memory.len() == SOUND_RAM
            && (is_near || !self.awake && self.played * SAMPLE <= time)
            && self.halves.iter().all(Half::is_possible)
    }

    fn register(&self, half: usize, at: usize) -> u16 {
        self.registers[half * 0x200 + at / 2]
    }

    /// A bit for each voice: the lower ones come first.
    fn voices(&self, half: usize, at: usize) -> u32 {
        u32::from(self.register(half, at)) | u32::from(self.register(half, at + 2)) << 16
    }

    /// A place in memory, in halfwords: the upper part comes first.
    fn address(&self, half: usize, at: usize) -> u32 {
        let high = u32::from(self.register(half, at) & 0xF);
        high << 16 | u32::from(self.register(half, at + 2))
    }

    /// The halfwords that somebody wants to know of.
    fn watched(&self) -> [Option<u32>; 2] {
        [0, 1].map(|half| {
            let on = self.register(half, register::ATTRIBUTES) & attribute::INTERRUPT != 0;
            (on && !self.halves[half].has_interrupt).then(|| self.address(half, register::WATCHED))
        })
    }

    /// Plays up to 32 samples; the streams do not go on to their next buffer within them.
    fn play(&mut self, count: usize) -> [bool; 2] {
        let watched = self.watched();
        let mut memory = std::mem::take(&mut self.memory);
        let mut ram = SoundRam {
            data: &mut memory,
            watched,
            was_touched: [false; 2],
        };
        let mut other: Sides = [[0; BATCH]; 2];
        for half in 0..2 {
            other = self.play_half(half, count, &other, &mut ram);
        }
        let was_touched = ram.was_touched;
        self.memory = memory;
        self.played += count as u64;
        if self.heard.len() < KEPT {
            let [left, right] = &other;
            for (left, right) in left.iter().zip(right).take(count) {
                self.heard.extend([*left as i16, *right as i16]);
            }
        }
        was_touched
    }

    fn play_half(
        &mut self,
        number: usize,
        count: usize,
        other: &Sides,
        ram: &mut SoundRam<'_>,
    ) -> Sides {
        let attributes = self.register(number, register::ATTRIBUTES);
        let mixer = self.register(number, register::MIXER);
        let [bent, noisy] = [register::BENT, register::NOISE].map(|at| self.voices(number, at));
        // Left, left echo, right, right echo.
        let sent = [0, 4, 8, 12].map(|at| self.voices(number, register::HEARD + at));
        let half = &mut self.halves[number];
        let noise = half.make_noise(attributes, count);

        let mut direct: Sides = [[0; BATCH]; 2];
        let mut echoes: Sides = [[0; BATCH]; 2];
        let mut played = [0; BATCH];
        let mut was_off = true;
        for (n, voice) in half.voices.iter_mut().enumerate() {
            let bit = 1 << n;
            if half.ending & bit != 0 {
                voice.key_off();
            }
            if half.starting & bit != 0 {
                half.ended &= !bit;
                voice.key_on(ram);
            }
            // Bending with silence changes nothing.
            let bender = (bent & bit != 0 && n > 0 && !was_off).then_some(played);
            was_off = voice.is_off();
            let is_over = if was_off && bender.is_none() {
                played = [0; BATCH];
                voice.pass(count, ram)
            } else {
                let noise = (noisy & bit != 0).then_some(&noise);
                voice.play(&mut played[..count], bender.as_ref(), noise, ram)
            };
            if is_over {
                half.ended |= bit;
            }
            for (side, volume) in voice.volume.iter_mut().enumerate() {
                if was_off {
                    volume.run(count, |_, _| {});
                    continue;
                }
                let is_heard = sent[side * 2] & bit != 0;
                let is_echoing = sent[side * 2 + 1] & bit != 0;
                let (direct, echoes) = (&mut direct[side], &mut echoes[side]);
                volume.run(count, |i, volume| {
                    let sample = scale(played[i % BATCH].into(), volume);
                    if is_heard {
                        direct[i % BATCH] += sample;
                    }
                    if is_echoing {
                        echoes[i % BATCH] += sample;
                    }
                });
            }
        }
        (half.starting, half.ending) = (0, 0);

        let first = self.played;
        for side in 0..2 {
            let is_on = |bit: u16| mixer & bit >> side != 0;
            let is_heard = attributes & attribute::HEARD == attribute::HEARD;
            if !is_heard || !is_on(mixer::VOICES) {
                direct[side] = [0; BATCH];
            }
            if !is_heard || !is_on(mixer::VOICES_ECHO) {
                echoes[side] = [0; BATCH];
            }
            let streamed = stream::samples(ram, number, side, first, count);
            for (samples, volume, heard, echoing) in [
                (&other[side], 2, mixer::OTHER, mixer::OTHER_ECHO),
                (&streamed, 4, mixer::STREAM, mixer::STREAM_ECHO),
            ] {
                let volume = half.volumes[volume + side].into();
                for i in 0..count {
                    let sample = scale(samples[i], volume);
                    if is_on(heard) {
                        direct[side][i] += sample;
                    }
                    if is_on(echoing) {
                        echoes[side][i] += sample;
                    }
                }
            }
        }
        let (is_odd, writes) = (first & 1 != 0, attributes & attribute::REVERB != 0);
        half.reverb
            .run(count, is_odd, writes, &echoes, &mut direct, ram);
        for (side, volume) in half.main.iter_mut().enumerate() {
            volume.run(count, |i, volume| {
                let sample = i32::from(clamp(direct[side][i % BATCH]));
                direct[side][i % BATCH] = clamp(scale(sample, volume)).into();
            });
        }
        direct
    }

    fn read(&self, half: usize, at: usize) -> u16 {
        let state = &self.halves[half];
        let part = |value: u32, upper: bool| (value >> if upper { 16 } else { 0 }) as u16;
        match at {
            0..0x180 => {
                let voice = &state.voices[at >> 4];
                match at & 0xF {
                    0xA => voice.envelope.level as u16,
                    0xC => voice.volume[0].now.level as u16,
                    0xE => voice.volume[1].now.level as u16,
                    _ => self.register(half, at),
                }
            }
            register::ADDRESSES..register::REVERB_START => {
                let at = at - register::ADDRESSES;
                let voice = &state.voices[at / 12];
                let place = [voice.start, voice.repeat, voice.address][at % 12 / 4];
                part(place, at & 2 == 0)
            }
            register::PLACE => part(state.place as u32, true),
            0x1AA => part(state.place as u32, false),
            register::ENDED => part(state.ended, false),
            0x342 => part(state.ended, true),
            _ => self.register(half, at),
        }
    }

    /// Everything before now has been played.
    fn write(&mut self, half: usize, at: usize, value: u16) {
        self.registers[half * 0x200 + at / 2] = value;
        let [place, watched_start, watched_end] = [
            register::PLACE,
            register::REVERB_START,
            register::REVERB_END,
        ]
        .map(|at| self.address(half, at));
        let pair = self.address(half, at & !3);
        let state = &mut self.halves[half];
        let voices = u32::from(value) << if at & 2 == 0 { 0 } else { 16 } & 0xFF_FFFF;
        match at {
            0..0x180 => {
                let voice = &mut state.voices[at >> 4];
                match at & 0xF {
                    side @ (0 | 2) => voice.volume[side / 2].write(value),
                    4 => voice.pitch = value,
                    rate @ (6 | 8) => voice.rates[rate / 2 - 3] = value,
                    0xA if !voice.is_off() => voice.envelope.level = value as i16,
                    _ => {}
                }
            }
            register::KEY_ON..register::KEY_OFF => state.starting |= voices,
            register::KEY_OFF..register::PLACE => state.ending |= voices,
            register::PLACE..register::DATA => state.place = place as usize,
            register::DATA => self.write_data(half, value),
            register::ADDRESSES..register::REVERB_START => {
                let offset = at - register::ADDRESSES;
                let voice = &mut state.voices[offset / 12];
                match offset % 12 / 4 {
                    0 => voice.start = pair,
                    1 => voice.repeat = pair,
                    _ => {}
                }
            }
            register::REVERB_START..register::REVERB_PLACES => {
                state.reverb.set_start(watched_start);
            }
            register::REVERB_PLACES..register::REVERB_END => {
                state.reverb.places[(at - register::REVERB_PLACES) / 4] = pair;
            }
            // Only the upper part counts: it ends with 128 KB.
            register::REVERB_END => state.reverb.end = watched_end | 0xFFFF,
            register::ATTRIBUTES if value & attribute::INTERRUPT == 0 => {
                state.has_interrupt = false;
            }
            _ => {}
        }
    }

    fn write_volume(&mut self, at: usize, value: u16) {
        self.registers[at / 2] = value;
        let at = at - register::VOLUMES;
        let half = &mut self.halves[at / 0x28];
        match at % 0x28 / 2 {
            side @ 0..2 => half.main[side].write(value),
            side @ 2..4 => half.reverb.volume[side - 2] = value as i16,
            n @ 4..8 => half.volumes[n - 2] = value as i16,
            n @ 10..20 => half.reverb.strengths[n - 10] = value as i16,
            _ => {}
        }
    }

    fn write_data(&mut self, half: usize, value: u16) {
        let state = &mut self.halves[half];
        self.memory[state.place % SOUND_RAM] = value;
        state.place = (state.place + 1) % SOUND_RAM;
    }

    /// The program's own transfers count for the interrupts, too.
    fn moved(&mut self, half: usize, count: usize) -> [bool; 2] {
        let from = self.halves[half].place as u32;
        self.watched()
            .map(|watched| watched.is_some_and(|at| at.wrapping_sub(from) < count as u32))
    }
}

impl Half {
    /// The noise that all voices of a half share (psx-spx, "SPU Noise Generator").
    fn make_noise(&mut self, attributes: u16, count: usize) -> [i16; BATCH] {
        let step = 4 + i32::from(attributes >> 8 & 3);
        let period = 0x2_0000 >> (attributes >> 10 & 15);
        let mut noise = [0; BATCH];
        for sample in &mut noise[..count] {
            self.noise_timer -= step;
            if self.noise_timer < 0 {
                let bits = self.noise as u16;
                let parity = (bits >> 15 ^ bits >> 12 ^ bits >> 11 ^ bits >> 10 ^ 1) & 1;
                self.noise = (bits << 1 | parity) as i16;
                self.noise_timer += period;
                if self.noise_timer < 0 {
                    self.noise_timer += period;
                }
            }
            *sample = self.noise;
        }
        noise
    }
}

impl Side {
    /// Plays everything up to now.
    pub(crate) fn run_sound(&mut self) {
        let due = self.now() / SAMPLE;
        if !self.sound.awake {
            self.sound.played = due;
            return;
        }
        while self.sound.played < due {
            let until_crossing = stream::BUFFER - self.sound.played % stream::BUFFER;
            let count = (due - self.sound.played)
                .min(until_crossing)
                .min(BATCH as u64);
            let touched = self.sound.play(count as usize);
            self.tell_of_sound(touched);
            if self.sound.played.is_multiple_of(stream::BUFFER) {
                self.streams_cross();
            }
        }
    }

    /// When somebody has to look again.
    fn plan_sound(&mut self) {
        let sound = &self.sound;
        let mut next = stream::BUFFER - sound.played % stream::BUFFER;
        if sound.watched().iter().any(Option::is_some) {
            next = next.min(WATCH);
        }
        let at = (sound.played + next) * SAMPLE;
        self.cancel(Due::Sound);
        self.due.push((at, Due::Sound));
        self.look = true;
    }

    pub(super) fn sound_due(&mut self) {
        self.run_sound();
        self.plan_sound();
    }

    fn tell_of_sound(&mut self, touched: [bool; 2]) {
        for (half, touched) in touched.into_iter().enumerate() {
            if touched && !self.sound.halves[half].has_interrupt {
                self.sound.halves[half].has_interrupt = true;
                self.interrupt(LINE);
            }
        }
    }

    pub fn read_sound(&mut self, at: u32) -> u16 {
        self.run_sound();
        let at = at as usize & 0x7FE;
        match (at >> 10, at & 0x3FE) {
            _ if at == register::INTERRUPTS => {
                let bit = |half: usize| u16::from(self.sound.halves[half].has_interrupt);
                bit(0) << 2 | bit(1) << 3
            }
            _ if at >= register::VOLUMES => self.sound.registers[at / 2],
            (half, register::STATUS) => {
                let runs = self.dma.channels[stream::channel(half)].chcr >> 24 & 1 != 0;
                let by_dma = self.sound.register(half, register::ATTRIBUTES) & attribute::DMA != 0;
                match (runs, by_dma) {
                    (true, _) => status::BUSY,
                    (false, true) => status::READY,
                    (false, false) => 0,
                }
            }
            (half, at) => self.sound.read(half, at),
        }
    }

    pub fn write_sound(&mut self, at: u32, value: u16) {
        self.run_sound();
        let slept = !std::mem::replace(&mut self.sound.awake, true);
        let at = at as usize & 0x7FE;
        let (half, place) = (at >> 10, at & 0x3FE);
        if (register::VOLUMES..register::VOLUMES_END).contains(&at) {
            self.sound.write_volume(at, value);
        } else {
            self.write_half(half, place, value);
        }
        if slept || place == register::ATTRIBUTES {
            self.plan_sound();
        }
    }

    fn write_half(&mut self, half: usize, place: usize, value: u16) {
        if place == register::DATA {
            let touched = self.sound.moved(half, 1);
            self.tell_of_sound(touched);
        }
        self.sound.write(half, place, value);
    }
}
