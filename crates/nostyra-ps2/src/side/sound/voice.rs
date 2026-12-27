//! One of the voices: compressed samples or noise, and how loud they are. Block format,
//! interpolation and envelope are those of the PlayStation before (psx-spx).

use super::envelope::{scale, Envelope, Rate, Volume};
use super::tables::GAUSS;

/// Samples that are worked out at once.
pub const BATCH: usize = 32;
/// Halfwords of sound memory.
pub const SOUND_RAM: usize = 0x10_0000;
/// Samples in a compressed block, and halfwords that it takes.
const BLOCK: usize = 28;
const BLOCK_SIZE: u32 = 8;
/// Samples of the block before that the interpolation still needs.
const EARLIER: usize = 3;
/// Bits of the position behind the point.
const POINT: u32 = 12;

mod phase {
    pub const OFF: u8 = 0;
    pub const ATTACK: u8 = 1;
    pub const DECAY: u8 = 2;
    pub const SUSTAIN: u8 = 3;
    pub const RELEASE: u8 = 4;
}

mod flag {
    pub const END: u16 = 1;
    pub const REPEAT: u16 = 2;
    pub const START: u16 = 4;
}

/// Sound memory, and who watches it.
pub struct SoundRam<'a> {
    pub data: &'a mut [u16],
    /// The halfwords that raise an interrupt when anybody touches them, for each half of the
    /// chip. None while nobody wants to know.
    pub watched: [Option<u32>; 2],
    pub was_touched: [bool; 2],
}

impl SoundRam<'_> {
    #[inline]
    pub fn touch(&mut self, at: u32, count: u32) {
        for (watched, was_touched) in self.watched.iter().zip(&mut self.was_touched) {
            *was_touched |= watched.is_some_and(|w| w.wrapping_sub(at) < count);
        }
    }

    #[inline]
    pub fn write(&mut self, at: u32, value: u16) {
        self.touch(at, 1);
        self.data[at as usize % SOUND_RAM] = value;
    }

    #[inline]
    pub fn read(&mut self, at: u32) -> u16 {
        self.touch(at, 1);
        self.data[at as usize % SOUND_RAM]
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Voice {
    /// Left and right.
    pub volume: [Volume; 2],
    pub pitch: u16,
    /// Where samples start, in halfwords.
    pub start: u32,
    /// Where they go on at the end.
    pub repeat: u32,
    /// Settings for the phases.
    pub rates: [u16; 2],
    phase: u8,
    pub envelope: Envelope,
    /// The current block, as halfwords.
    pub address: u32,
    flags: u16,
    /// The position in the block, with 12 bits behind the point.
    position: u32,
    samples: [i16; EARLIER + BLOCK],
}

kept!(Voice {
    volume,
    pitch,
    start,
    repeat,
    rates,
    phase,
    envelope,
    address,
    flags,
    position,
    samples
});

impl Default for Voice {
    fn default() -> Self {
        Self::new()
    }
}

impl Voice {
    pub fn new() -> Self {
        Self {
            volume: [Volume::default(); 2],
            pitch: 0,
            start: 0,
            repeat: 0,
            rates: [0; 2],
            phase: phase::OFF,
            envelope: Envelope::default(),
            address: 0,
            flags: 0,
            position: 0,
            samples: [0; EARLIER + BLOCK],
        }
    }

    pub fn is_possible(&self) -> bool {
        self.position < (BLOCK as u32) << POINT && self.address < 2 * SOUND_RAM as u32
    }

    pub fn key_on(&mut self, ram: &mut SoundRam<'_>) {
        self.phase = phase::ATTACK;
        self.envelope = Envelope::default();
        self.address = self.start & !(BLOCK_SIZE - 1);
        self.position = 0;
        self.samples = [0; EARLIER + BLOCK];
        self.enter_block(ram);
    }

    pub fn key_off(&mut self) {
        if self.phase != phase::OFF {
            self.phase = phase::RELEASE;
        }
    }

    pub fn silence(&mut self) {
        self.phase = phase::OFF;
        self.envelope.level = 0;
    }

    pub fn is_off(&self) -> bool {
        self.phase == phase::OFF
    }

    /// Reads the header of the current block, and its samples if anybody can hear them.
    fn enter_block(&mut self, ram: &mut SoundRam<'_>) {
        let at = self.address as usize % SOUND_RAM;
        ram.touch(at as u32, BLOCK_SIZE);
        let Some(&[header, ref words @ ..]) = ram.data[at..].first_chunk::<8>() else {
            return;
        };
        self.flags = header >> 8;
        if self.flags & flag::START != 0 {
            self.repeat = at as u32;
        }
        if self.phase == phase::OFF {
            return;
        }
        self.samples.copy_within(BLOCK.., 0);
        let shift = match header & 15 {
            shift @ 0..13 => shift,
            _ => 9,
        };
        let (new, old) = match header >> 4 & 7 {
            0 => (0, 0),
            1 => (60, 0),
            2 => (115, -52),
            3 => (98, -55),
            _ => (122, -60),
        };
        let [_, mut older, mut last] = [0, 1, 2].map(|i| i32::from(self.samples[i]));
        for (i, sample) in self.samples[EARLIER..].iter_mut().enumerate() {
            let bits = words[i / 4] >> (4 * (i % 4)) << 12;
            let value = i32::from(bits as i16 >> shift) + ((last * new + older * old + 32) >> 6);
            older = last;
            last = value.clamp(-0x8000, 0x7FFF);
            *sample = last as i16;
        }
    }

    /// Goes to the next block. True if this one was the last.
    fn leave_block(&mut self, ram: &mut SoundRam<'_>) -> bool {
        let is_last = self.flags & flag::END != 0;
        if is_last {
            self.address = self.repeat & !(BLOCK_SIZE - 1);
            if self.flags & flag::REPEAT == 0 {
                self.silence();
            }
        } else {
            self.address = (self.address + BLOCK_SIZE) % SOUND_RAM as u32;
        }
        self.enter_block(ram);
        is_last
    }

    /// Moves on without a sound. True if the end was reached.
    pub fn pass(&mut self, count: usize, ram: &mut SoundRam<'_>) -> bool {
        self.position += u32::from(self.pitch.min(0x4000)) * count as u32;
        self.cross_blocks(ram)
    }

    #[inline]
    fn cross_blocks(&mut self, ram: &mut SoundRam<'_>) -> bool {
        let mut is_over = false;
        while self.position >= (BLOCK as u32) << POINT {
            self.position -= (BLOCK as u32) << POINT;
            is_over |= self.leave_block(ram);
        }
        is_over
    }

    /// Fills `output` with the next samples, before the volume for each side. `bender` are
    /// those of the voice before, if they change the pitch. True if the end was reached.
    pub fn play(
        &mut self,
        output: &mut [i16],
        bender: Option<&[i16; BATCH]>,
        noise: Option<&[i16; BATCH]>,
        ram: &mut SoundRam<'_>,
    ) -> bool {
        let mut is_over = false;
        let mut rate = self.rate();
        let mut pace = self.envelope.pace(rate);
        for (i, output) in output.iter_mut().enumerate() {
            let sample = match noise {
                Some(noise) => noise[i % BATCH].into(),
                None => self.sample(),
            };
            *output = scale(sample, self.envelope.level.into()) as i16;
            if self.envelope.tick(rate, &mut pace) && self.change_phase() {
                rate = self.rate();
                pace = self.envelope.pace(rate);
            }
            let step = match bender {
                Some(bender) => {
                    // The pitch is taken as a signed number here, by mistake.
                    let factor = i32::from(bender[i % BATCH]) + 0x8000;
                    scale((self.pitch as i16).into(), factor) as u32 & 0xFFFF
                }
                None => self.pitch.into(),
            };
            self.position += step.min(0x4000);
            if self.position >= (BLOCK as u32) << POINT {
                is_over |= self.cross_blocks(ram);
                if self.phase == phase::OFF {
                    rate = self.rate();
                    pace = self.envelope.pace(rate);
                }
            }
        }
        is_over
    }

    /// The value at the current position, between four samples.
    #[inline]
    fn sample(&self) -> i32 {
        let at = (self.position >> POINT) as usize % BLOCK;
        let i = (self.position >> 4 & 0xFF) as usize;
        let Some(&[oldest, older, old, new]) = self.samples[at..].first_chunk::<4>() else {
            return 0;
        };
        let part = |weight: usize, sample: i16| scale(sample.into(), GAUSS[weight].into());
        part(0xFF - i, oldest) + part(0x1FF - i, older) + part(0x100 + i, old) + part(i, new)
    }

    fn rate(&self) -> Rate {
        let [low, high] = self.rates;
        match self.phase {
            phase::ATTACK => Rate::attack(low),
            phase::DECAY => Rate::decay(low),
            phase::SUSTAIN => Rate::sustain(high),
            _ => Rate::release(high),
        }
    }

    /// Looks whether the level has come to where the phase ends.
    fn change_phase(&mut self) -> bool {
        let level = i32::from(self.envelope.level);
        let lowest = (i32::from(self.rates[0] & 15) + 1) << 11;
        let next = match self.phase {
            phase::ATTACK if level < 0x7FFF => return false,
            phase::ATTACK | phase::DECAY if level <= lowest => phase::SUSTAIN,
            phase::ATTACK => phase::DECAY,
            phase::RELEASE if level == 0 => phase::OFF,
            _ => return false,
        };
        let has_changed = next != self.phase;
        self.phase = next;
        has_changed
    }
}
