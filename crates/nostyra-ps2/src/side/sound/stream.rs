//! Data on its way between the two memories: samples for voices, as fast as the bus, and
//! streams, which are heard as they come. A stream has two buffers for each side; while
//! one is played the other one is filled.

use super::{register, SoundRam, BATCH, SAMPLE, SOUND_RAM};
use crate::side::{dma, Side};

/// Samples in a buffer.
pub const BUFFER: u64 = 0x100;
/// Bytes that fill one for both sides: first all of the left one.
const FILLING: u32 = 0x400;
/// Where the buffers are, in halfwords: left, left, right, right, for each half.
const PLACE: u32 = 0x2000;

pub const fn channel(half: usize) -> usize {
    if half == 0 {
        dma::SOUND_0
    } else {
        dma::SOUND_1
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Stream {
    /// What its DMA has moved, and what is left, in bytes.
    moved: u32,
    left: u32,
    /// How far the buffer that is not played is filled.
    filled: u32,
}

kept!(Stream {
    moved,
    left,
    filled
});

impl Stream {
    pub fn is_possible(&self) -> bool {
        self.moved.max(self.left) <= 1 << 28 && self.filled <= 1 << 12
    }
}

/// What the buffers hold for a side from a sample on.
pub fn samples(
    ram: &mut SoundRam<'_>,
    half: usize,
    side: usize,
    first: u64,
    count: usize,
) -> [i32; BATCH] {
    let place = PLACE + half as u32 * 0x400 + side as u32 * 0x200;
    let from = place + (first % (2 * BUFFER)) as u32;
    ram.touch(from, count as u32);
    let mut samples = [0; BATCH];
    let data = &ram.data[from as usize..][..count];
    for (sample, data) in samples.iter_mut().zip(data) {
        *sample = i32::from(*data as i16);
    }
    samples
}

impl Side {
    fn streams(&self, half: usize) -> bool {
        self.sound.register(half, register::STREAM) >> half & 1 != 0
    }

    /// Moves the data, or begins to; gives the cycles that takes.
    pub fn start_sound_dma(&mut self, half: usize) -> u32 {
        self.run_sound();
        let channel = self.dma.channels[channel(half)];
        let words = channel.words();
        if self.streams(half) && channel.leaves_memory() {
            let stream = &mut self.sound.halves[half].stream;
            (stream.moved, stream.left) = (0, words * 4);
            self.fill_buffer(half);
            // It is over when the last part has gone into a buffer.
            let left = self.sound.halves[half].stream.left.div_ceil(FILLING);
            if left == 0 {
                return words;
            }
            let crossing = (self.sound.played / BUFFER + u64::from(left)) * BUFFER;
            return (crossing * SAMPLE - self.now()) as u32 + 1;
        }
        let touched = self.sound.moved(half, words as usize * 2);
        self.tell_of_sound(touched);
        if channel.leaves_memory() {
            let data = self.stretch(channel.madr, words * 4).to_vec();
            for pair in data.as_chunks::<2>().0 {
                self.sound.write_data(half, u16::from_le_bytes(*pair));
            }
        } else {
            let place = &mut self.sound.halves[half].place;
            let from = *place;
            *place = (from + words as usize * 2) % SOUND_RAM;
            let data: Vec<u8> = (0..words as usize * 2)
                .flat_map(|i| self.sound.memory[(from + i) % SOUND_RAM].to_le_bytes())
                .collect();
            self.put(channel.madr, &data);
        }
        words * 4
    }

    /// The other buffers are played from now on.
    pub fn streams_cross(&mut self) {
        for half in 0..2 {
            self.sound.halves[half].stream.filled = 0;
            self.fill_buffer(half);
        }
    }

    /// Fills the buffer that is not played as far as there is data.
    fn fill_buffer(&mut self, half: usize) {
        let stream = self.sound.halves[half].stream;
        let count = stream.left.min(FILLING - stream.filled);
        if count == 0 {
            return;
        }
        let from = self.dma.channels[channel(half)].madr + stream.moved;
        let data = self.stretch(from, count).to_vec();
        let waiting = (self.sound.played / BUFFER + 1) % 2;
        let place = PLACE as usize + half * 0x400 + waiting as usize * BUFFER as usize;
        for (i, pair) in data.as_chunks::<2>().0.iter().enumerate() {
            let at = stream.filled as usize / 2 + i;
            let side = at / BUFFER as usize;
            self.sound.memory[place + side * 0x200 + at % BUFFER as usize] =
                u16::from_le_bytes(*pair);
        }
        let stream = &mut self.sound.halves[half].stream;
        stream.filled += count;
        stream.moved += count;
        stream.left -= count;
    }

    pub fn sound_dma_place(&mut self, half: usize) -> u32 {
        self.run_sound();
        let channel = &self.dma.channels[channel(half)];
        if channel.chcr >> 24 & 1 != 0 && self.streams(half) {
            channel.madr + self.sound.halves[half].stream.moved
        } else {
            channel.madr
        }
    }

    pub fn sound_dma_done(&mut self, half: usize) {
        self.run_sound();
        let stream = &mut self.sound.halves[half].stream;
        (stream.moved, stream.left) = (0, 0);
    }
}
