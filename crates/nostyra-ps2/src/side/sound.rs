//! The sound chip: two halves with 24 voices each and 2 MB of memory. So far it keeps its
//! registers and takes data; it makes no sound yet.

use super::{dma, Side};

const BYTES: usize = 2 << 20;
/// Cycles for a pair of samples at 48 kHz.
const SAMPLE: u32 = 768;

mod register {
    pub const ATTRIBUTES: u32 = 0x19A;
    pub const PLACE: u32 = 0x1A8;
    pub const DATA: u32 = 0x1AC;
    pub const STREAM: u32 = 0x1B0;
    pub const STATUS: u32 = 0x344;
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Half {
    /// Where the next data goes, in halfwords.
    place: usize,
    /// When its DMA began, and how long it takes.
    began: u64,
    takes: u64,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Sound {
    registers: Vec<u16>,
    memory: Vec<u8>,
    halves: [Half; 2],
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            registers: vec![0; 0x400],
            memory: vec![0; BYTES],
            halves: Default::default(),
        }
    }
}

impl Sound {
    fn register(&self, half: usize, at: u32) -> u16 {
        self.registers[half * 0x200 + at as usize / 2]
    }

    fn streams(&self, half: usize) -> bool {
        self.register(half, register::STREAM) >> half & 1 != 0
    }

    fn set_place(&mut self, half: usize) {
        let high = usize::from(self.register(half, register::PLACE) & 0xF);
        let low = usize::from(self.register(half, register::PLACE + 2));
        self.halves[half].place = high << 16 | low;
    }

    fn write_data(&mut self, half: usize, value: [u8; 2]) {
        let at = self.halves[half].place * 2 & (BYTES - 1);
        self.memory[at..at + 2].copy_from_slice(&value);
        self.halves[half].place += 1;
    }
}

const fn channel(half: usize) -> usize {
    if half == 0 {
        dma::SOUND_0
    } else {
        dma::SOUND_1
    }
}

impl Side {
    pub fn read_sound(&mut self, at: u32) -> u16 {
        let (half, at) = ((at >> 10 & 1) as usize, at & 0x3FE);
        match at {
            register::STATUS => {
                let runs = self.dma.channels[channel(half)].chcr >> 24 & 1 != 0;
                if runs {
                    0x400
                } else {
                    0x80
                }
            }
            _ => self.sound.register(half, at),
        }
    }

    pub fn write_sound(&mut self, at: u32, value: u16) {
        self.sound.registers[at as usize / 2] = value;
        let (half, at) = ((at >> 10 & 1) as usize, at & 0x3FE);
        match at {
            register::PLACE | 0x1AA => self.sound.set_place(half),
            register::DATA => self.sound.write_data(half, value.to_le_bytes()),
            register::ATTRIBUTES => {}
            _ => {}
        }
    }

    /// Moves the data; gives the cycles that takes.
    pub fn start_sound_dma(&mut self, half: usize) -> u32 {
        let channel = self.dma.channels[channel(half)];
        let words = channel.words();
        let streams = self.sound.streams(half);
        // A stream is played as it comes; the rest goes as fast as the bus.
        let takes = if streams { words * SAMPLE } else { words * 4 };
        self.sound.halves[half].began = self.now();
        self.sound.halves[half].takes = takes.into();
        if streams {
            return takes;
        }
        if channel.from_memory() {
            let data = self.stretch(channel.madr, words * 4).to_vec();
            for pair in data.as_chunks::<2>().0 {
                self.sound.write_data(half, *pair);
            }
        } else {
            let from = self.sound.halves[half].place * 2 & (BYTES - 1);
            let to = (from + words as usize * 4).min(BYTES);
            let data = self.sound.memory[from..to].to_vec();
            self.put(channel.madr, &data);
        }
        takes
    }

    pub fn sound_dma_place(&self, half: usize) -> u32 {
        let channel = &self.dma.channels[channel(half)];
        let sound = &self.sound.halves[half];
        if channel.chcr >> 24 & 1 == 0 || sound.takes == 0 {
            return channel.madr;
        }
        let bytes = u64::from(channel.words()) * 4;
        let done = bytes * (self.now() - sound.began).min(sound.takes) / sound.takes;
        channel.madr + (done as u32 & !63)
    }

    pub fn sound_dma_done(&mut self, half: usize) {
        self.sound.halves[half].takes = 0;
    }
}
