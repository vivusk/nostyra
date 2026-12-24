//! The YM2413, a small FM chip that Japanese Master Systems have: nine channels of two
//! operators, or six and five drums.
//!
//! Programs cannot read anything from it, so without a listener only its envelopes and
//! phases go on.

mod slot;
mod tables;
#[cfg(test)]
mod tests;

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::fm_waves::{Waves, WAVES};
use crate::step_buffer::StepBuffer;
use slot::{Setting, Slot};
use tables::INSTRUMENTS;

/// Processor clocks per sample.
const SAMPLE: i32 = 72;
/// The slow oscillators only move every so many samples.
const SLOW: u32 = 64;
/// Steps of the tremolo, up and down again.
const TREMOLO: u32 = 26 * 8;
/// Vibrato in quarters.
const VIBRATO: [i32; 8] = [0, 1, 2, 1, 0, -1, -2, -1];
/// From this attenuation on nothing is left of a wave.
const INAUDIBLE: u32 = 0x88;

pub struct Ym2413 {
    registers: [u8; 0x40],
    address: u8,
    /// Port F2: whether this chip and the other one are heard.
    select: u8,
    slots: [Slot; 18],
    /// Samples made so far.
    counter: u32,
    /// Everything up to here has been worked off.
    clock: i32,

    /// Settings of the slots are old.
    stale: bool,
    /// Only for the ear: the last two waves of the modulators, the noise and the level
    /// played now. They stand still or are 0 while nobody listens.
    before: [[i32; 2]; 9],
    noise: u32,
    level: i32,
    samples: Vec<i32>,
}

state_fields!(Ym2413: registers, address, select, slots, counter, clock, before, noise);

impl Ym2413 {
    pub fn new() -> Self {
        Self {
            registers: [0; 0x40],
            address: 0,
            select: 0,
            slots: [Slot::default(); 18],
            counter: 0,
            clock: 0,
            stale: true,
            before: [[0; 2]; 9],
            noise: 1,
            level: 0,
            samples: Vec::with_capacity(1024),
        }
    }

    pub fn reset(&mut self) {
        *self = Self {
            clock: self.clock,
            level: self.level,
            ..Self::new()
        };
    }

    pub fn rebase(&mut self, clocks: i32) {
        self.clock -= clocks;
    }

    pub fn select(&self) -> u8 {
        self.select
    }

    pub fn write_select(&mut self, value: u8, now: i32, out: Option<&mut StepBuffer>) {
        self.run(now, out);
        self.select = value & 3;
    }

    /// Whether the simple sound chip is heard.
    pub fn lets_psg_through(&self) -> bool {
        matches!(self.select, 0 | 3)
    }

    pub fn write_address(&mut self, value: u8) {
        self.address = value & 0x3F;
    }

    pub fn write_data(&mut self, value: u8, now: i32, out: Option<&mut StepBuffer>) {
        self.run(now, out);
        self.registers[usize::from(self.address)] = value;
        self.refresh();
        self.press_keys();
    }

    fn drums(&self) -> bool {
        self.registers[0x0E] & 0x20 != 0
    }

    fn press_keys(&mut self) {
        let drums = if self.drums() {
            self.registers[0x0E] & 0x1F
        } else {
            0
        };
        for (number, slot) in self.slots.iter_mut().enumerate() {
            // Bass drum, both slots; hi-hat and snare drum; tom-tom and cymbal.
            let drum = match number {
                12 | 13 => 0x10,
                14 => 0x01,
                15 => 0x08,
                16 => 0x04,
                17 => 0x02,
                _ => 0,
            };
            let key = self.registers[0x20 + number / 2] & 0x10 != 0;
            slot.press(key || drums & drum != 0);
        }
    }

    /// Works out what the slots need from the registers and the slow oscillators.
    fn refresh(&mut self) {
        self.stale = false;
        let drums = self.drums();
        let bend = VIBRATO[(self.counter >> 10 & 7) as usize];
        for (number, slot) in self.slots.iter_mut().enumerate() {
            let (channel, second) = (number / 2, number & 1);
            let low = u16::from(self.registers[0x10 + channel]);
            let high = u16::from(self.registers[0x20 + channel]);
            let choice = self.registers[0x30 + channel];
            let drum = drums && channel >= 6;
            let instrument = match choice >> 4 {
                _ if drum => &INSTRUMENTS[9 + channel],
                0 => {
                    let own: &[u8; 8] = self.registers.first_chunk().unwrap_or(&INSTRUMENTS[0]);
                    own
                }
                number => &INSTRUMENTS[usize::from(number) - 1],
            };
            let volume = if second != 0 {
                choice & 0xF
            } else {
                choice >> 4
            };
            let loss = if second != 0 || drum && channel > 6 {
                u32::from(volume) * 8
            } else {
                u32::from(instrument[2] & 0x3F) * 2
            };
            slot.set(&Setting {
                bytes: std::array::from_fn(|pair| instrument[pair * 2 + second]),
                frequency: low | (high & 0xF) << 8,
                sustain: high & 0x20 != 0,
                loss,
                half: instrument[3] & if second != 0 { 0x10 } else { 0x08 } != 0,
                bend,
                releases: second != 0 || drum,
            });
        }
    }

    /// Works off all samples up to `now` and writes them to `out`, if somebody listens.
    pub fn run(&mut self, now: i32, out: Option<&mut StepBuffer>) {
        let count = (now - self.clock) / SAMPLE;
        if count <= 0 {
            return;
        }
        let start = self.clock;
        self.clock += count * SAMPLE;
        let heard = self.select & 1 != 0;
        self.samples.clear();
        self.samples.resize(count as usize, 0);
        let mut samples = std::mem::take(&mut self.samples);
        let mut rest = &mut samples[..];
        while !rest.is_empty() {
            if self.stale {
                self.refresh();
            }
            let some = (SLOW - self.counter % SLOW).min(rest.len() as u32);
            let (now, later) = rest.split_at_mut(some as usize);
            self.run_block(now, out.is_some() && heard);
            self.counter = self.counter.wrapping_add(some);
            self.stale |= self.counter.is_multiple_of(0x400);
            rest = later;
        }
        if let Some(out) = out {
            for (at, &sample) in samples.iter().enumerate() {
                if sample != self.level {
                    let change = sample - self.level;
                    out.step(start + at as i32 * SAMPLE, [change; 2]);
                    self.level = sample;
                }
            }
        }
        self.samples = samples;
    }

    /// Samples during which the slow oscillators stand still.
    fn run_block(&mut self, out: &mut [i32], listening: bool) {
        let place = self.counter / SLOW % TREMOLO;
        let place = place / 8;
        let dimmed = if place < 13 { place } else { 25 - place };
        let melodies = if self.drums() { 7 } else { 9 };
        for channel in 0..melodies {
            self.run_channel(channel, out, listening, dimmed);
        }
        if self.drums() {
            self.run_drums(out, listening, dimmed);
        }
    }

    fn run_channel(&mut self, channel: usize, out: &mut [i32], listening: bool, dimmed: u32) {
        let waves: &Waves = &WAVES;
        let count = out.len() as u32;
        let Some([first, second]) = self.slots[channel * 2..].first_chunk_mut::<2>() else {
            return;
        };
        let feedback = {
            let choice = usize::from(self.registers[0x30 + channel] >> 4);
            let value = match choice {
                _ if channel == 6 && self.registers[0x0E] & 0x20 != 0 => INSTRUMENTS[15][3],
                0 => self.registers[3],
                number => INSTRUMENTS[number - 1][3],
            };
            match value & 7 {
                0 => 31,
                value => 9 - u32::from(value),
            }
        };
        // The bass drum is as loud as two channels.
        let louder = u32::from(channel == 6 && self.registers[0x0E] & 0x20 != 0);
        let mut before = self.before[channel];
        let mut done = 0;
        while done < count {
            let counter = self.counter.wrapping_add(done);
            first.tick(counter);
            second.tick(counter);
            let waits = [first.waits_for(), second.waits_for()];
            let quiet = match waits.into_iter().flatten().min() {
                Some(bits) => (1 << bits) - (counter & ((1 << bits) - 1)),
                None => count,
            };
            let some = quiet.min(count - done);
            let loss = [&*first, &*second]
                .map(|slot| slot.level() + slot.loss + if slot.tremolo { dimmed } else { 0 });
            if listening && !second.is_silent() && loss[1] < INAUDIBLE {
                let (from, to) = (done as usize, (done + some) as usize);
                for sample in &mut out[from..to] {
                    let own = (before[0] + before[1]) >> feedback;
                    let bend = wave(waves, first, own, loss[0]);
                    before = [before[1], bend];
                    let level = wave(waves, second, bend, loss[1]);
                    *sample += converted(level) << louder;
                    first.phase = first.phase.wrapping_add(first.step);
                    second.phase = second.phase.wrapping_add(second.step);
                }
            } else {
                before = [0; 2];
                first.phase = first.phase.wrapping_add(first.step.wrapping_mul(some));
                second.phase = second.phase.wrapping_add(second.step.wrapping_mul(some));
            }
            done += some;
        }
        first.phase &= 0x7_FFFF;
        second.phase &= 0x7_FFFF;
        self.before[channel] = before;
    }

    /// The last two channels as hi-hat, snare drum, tom-tom and cymbal.
    fn run_drums(&mut self, out: &mut [i32], listening: bool, dimmed: u32) {
        let waves: &Waves = &WAVES;
        let Some([hat, snare, tom, cymbal]) = self.slots[14..].first_chunk_mut::<4>() else {
            return;
        };
        if [&hat, &snare, &tom, &cymbal]
            .iter()
            .all(|slot| slot.rests())
        {
            for slot in [hat, snare, tom, cymbal] {
                let way = slot.step.wrapping_mul(out.len() as u32);
                slot.phase = slot.phase.wrapping_add(way) & 0x7_FFFF;
            }
            return;
        }
        for (at, sample) in out.iter_mut().enumerate() {
            let counter = self.counter.wrapping_add(at as u32);
            for slot in [&mut *hat, &mut *snare, &mut *tom, &mut *cymbal] {
                slot.tick(counter);
            }
            if listening {
                let (h, c) = (hat.phase >> 9, cymbal.phase >> 9);
                let metal = ((h >> 2 ^ h >> 7) | (h >> 3 ^ c >> 5) | (c >> 3 ^ c >> 5)) & 1;
                let noise = self.noise & 1;
                self.noise = self.noise >> 1 ^ if noise != 0 { 0x40_0181 } else { 0 };
                let places = [
                    metal << 9 | 0x34 << ((metal ^ noise) << 1),
                    (0x100 << (h >> 8 & 1)) ^ noise << 8,
                    tom.phase >> 9,
                    metal << 9 | 0x100,
                ];
                for (slot, place) in [&*hat, &*snare, &*tom, &*cymbal].into_iter().zip(places) {
                    let loss = slot.level() + slot.loss + if slot.tremolo { dimmed } else { 0 };
                    if !slot.is_silent() && loss < INAUDIBLE {
                        *sample += converted(waves.wave(place as i32, loss * 4) >> 1) * 2;
                    }
                }
            }
            for slot in [&mut *hat, &mut *snare, &mut *tom, &mut *cymbal] {
                slot.phase = slot.phase.wrapping_add(slot.step) & 0x7_FFFF;
            }
        }
    }

    /// Clears what only the ear notices.
    #[cfg(test)]
    pub fn forget_sound(&mut self) {
        (self.before, self.noise) = ([[0; 2]; 9], 0);
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>, now: i32) {
        StateItem::sync(self, codec);
        if codec.is_loading() {
            self.address &= 0x3F;
            self.select &= 3;
            self.clock = self.clock.clamp(now - 2 * SAMPLE, now + SAMPLE);
            for slot in &mut self.slots {
                slot.limit();
            }
            for wave in self.before.as_flattened_mut() {
                *wave = (*wave).clamp(-0x2000, 0x1FFF);
            }
            self.noise &= 0x7F_FFFF;
            self.stale = true;
        }
    }
}

#[inline]
fn wave(waves: &Waves, slot: &Slot, bend: i32, loss: u32) -> i32 {
    let place = (slot.phase >> 9) as i32 + bend;
    if slot.half && place & 0x200 != 0 {
        return 0;
    }
    waves.wave(place, loss * 4) >> 1
}

/// The chip's converter has nine bits.
#[inline]
fn converted(level: i32) -> i32 {
    level & -16
}
