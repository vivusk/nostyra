//! The sound processor from the outside: mailboxes, its memory, the sound buffer. The
//! program in it is not run; its answers to the game are made here.

use std::collections::VecDeque;

use crate::console::{Console, Event, CPU_HZ};

const CONTROL: u32 = 0x500A;
const ARAM_BYTES: usize = 16 * 1024 * 1024;

pub struct Dsp {
    pub aram: Vec<u8>,
    /// Words for the processor, and whether each one comes with an interrupt.
    mail: VecDeque<(u32, bool)>,
    heard: u16,
    /// Words the game has sent, for finding out what it wants.
    pub log: Vec<u32>,
    /// The start-up program reads pairs of words: what, and the value.
    booting: bool,
    announced: Option<u32>,
    /// Where the running program began: tells the two families apart.
    starts_at: u32,
    words_left: u32,
    blocks_left: u32,
    pub stream_since: u64,
    pub samples: Vec<i16>,
    pub record: bool,
}

impl Default for Dsp {
    fn default() -> Self {
        Self {
            aram: vec![0; ARAM_BYTES],
            mail: VecDeque::new(),
            heard: 0,
            log: Vec::new(),
            booting: true,
            announced: None,
            starts_at: 0,
            words_left: 0,
            blocks_left: 0,
            stream_since: 0,
            samples: Vec::new(),
            record: false,
        }
    }
}

impl Console {
    pub fn dsp_read(&mut self, at: u32) -> u16 {
        match at {
            // The program always has read the last word.
            0x5000 => self.hw.get(at) & 0x7FFF,
            0x5004 => self
                .dsp
                .mail
                .front()
                .map_or(0, |(word, _)| (word >> 16) as u16 | 0x8000),
            0x5006 => {
                let word = self.dsp.mail.pop_front().map_or(0, |(word, _)| word as u16);
                if let Some(&(_, true)) = self.dsp.mail.front() {
                    self.dsp_interrupt(0x80);
                }
                word
            }
            0x5016 => 1,
            0x503A => self.dsp.blocks_left as u16,
            _ => self.hw.get(at),
        }
    }

    pub fn dsp_write(&mut self, at: u32, value: u16) {
        match at {
            0x5000 => self.dsp.heard = value,
            0x5002 => {
                let word = u32::from(self.dsp.heard) << 16 | u32::from(value);
                self.dsp_hears(word);
            }
            CONTROL => {
                let old = self.hw.get(at);
                let flags = old & 0xA8 & !value;
                self.hw.set(at, value & 0x0956 | flags);
                if value & 1 != 0 {
                    self.dsp.mail.clear();
                    self.dsp.booting = true;
                    self.dsp.announced = None;
                    self.dsp.words_left = 0;
                }
                if old & 4 != 0 && value & 4 == 0 && self.dsp.booting && self.dsp.mail.is_empty() {
                    self.dsp.mail.push_back((0x8071_FEED, false));
                }
                self.look_for_interrupts();
            }
            0x502A => {
                self.hw.set(at, value);
                self.aram_copy();
            }
            0x5036 => {
                let started = value & 0x8000 != 0 && self.hw.get(at) & 0x8000 == 0;
                self.hw.set(at, value);
                if started {
                    self.start_audio_block();
                } else if value & 0x8000 == 0 {
                    self.cancel(Event::AudioBlock);
                }
            }
            _ => self.hw.set(at, value),
        }
    }

    fn dsp_interrupt(&mut self, flag: u16) {
        self.hw.set(CONTROL, self.hw.get(CONTROL) | flag);
        self.look_for_interrupts();
    }

    /// Puts a word into the mailbox, with an interrupt.
    pub fn dsp_says(&mut self, word: u32) {
        self.dsp.mail.push_back((word, true));
        if self.dsp.mail.len() == 1 {
            self.dsp_interrupt(0x80);
        }
    }

    fn dsp_hears(&mut self, word: u32) {
        if self.dsp.log.len() == 4000 {
            self.dsp.log.drain(..2000);
        }
        self.dsp.log.push(word);
        if self.dsp.booting {
            match self.dsp.announced.take() {
                None => self.dsp.announced = Some(word),
                // The program's first instruction: it starts.
                Some(0x80F3_D001) => {
                    self.dsp.starts_at = word;
                    self.dsp.booting = false;
                    self.dsp_says(0xDCD1_0000);
                    // The sound program of Nintendo's own games says one word more.
                    if self.dsp.starts_at == 0 {
                        self.dsp.mail.push_back((0xF355_1111, false));
                    }
                }
                Some(_) => {}
            }
            return;
        }
        self.sound_program_hears(word);
    }

    fn sound_program_hears(&mut self, word: u32) {
        if self.dsp.starts_at == 0 {
            return self.count_words(word);
        }
        // The program of the development kit: a list of sound commands was announced, and
        // this is where it lies. Say that it is done.
        if self.dsp.announced.take() == Some(0xBABE) {
            self.dsp_says(0xDCD1_0002);
        } else {
            self.dsp.announced = Some(word >> 16);
        }
    }

    /// Nintendo's own program: a number of words, then the words. The first says what to
    /// do; its upper half comes back when that is done.
    fn count_words(&mut self, word: u32) {
        if self.dsp.words_left == 0 {
            self.dsp.words_left = word.max(1);
            self.dsp.announced = None;
            return;
        }
        let command = *self.dsp.announced.get_or_insert(word);
        self.dsp.words_left -= 1;
        if self.dsp.words_left != 0 || command >> 31 == 0 {
            return;
        }
        self.dsp_answers(command >> 16);
        if command >> 24 == 0x82 {
            // A piece of sound is mixed.
            self.dsp_answers(0xFF00);
        }
    }

    fn dsp_answers(&mut self, answer: u32) {
        self.dsp_says(0xDCD1_0004);
        self.dsp.mail.push_back((0xF355_0000 | answer, false));
    }

    fn aram_copy(&mut self) {
        let (main, sound) = (self.hw.get32(0x5020), self.hw.get32(0x5024));
        let count = self.hw.get32(0x5028);
        let bytes = (count & 0x03FF_FFE0) as usize;
        let sound = sound as usize & 0x3FF_FFFF;
        let sound_end = (sound + bytes).min(ARAM_BYTES);
        let there = sound_end.saturating_sub(sound);
        if count >> 31 != 0 {
            let mut data = vec![0; bytes];
            if there != 0 {
                data[..there].copy_from_slice(&self.dsp.aram[sound..sound_end]);
            }
            if let Some(block) = self.ram_block(main, bytes) {
                block.copy_from_slice(&data);
            }
            self.forget_code(main, bytes as u32);
        } else if there != 0 {
            if let Some(block) = self.ram_block(main, bytes) {
                let data = block[..there].to_vec();
                self.dsp.aram[sound..sound_end].copy_from_slice(&data);
            }
        }
        self.hw.set32(0x5028, 0);
        self.dsp_interrupt(0x20);
    }

    /// The buffer of finished sound begins to play.
    fn start_audio_block(&mut self) {
        let blocks = u32::from(self.hw.get(0x5036) & 0x7FFF);
        self.dsp.blocks_left = 0;
        if self.dsp.record {
            let from = self.hw.get32(0x5030);
            let data = self
                .ram_block(from, blocks as usize * 32)
                .map(|b| b.to_vec())
                .unwrap_or_default();
            let samples = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_be_bytes([b[0], b[1]]));
            self.dsp.samples.extend(samples);
        }
        let rate = if self.hw.get32(0x6C00) & 0x40 != 0 {
            48_000
        } else {
            32_000
        };
        let frames = u64::from(blocks.max(1)) * 8;
        self.schedule(Event::AudioBlock, frames * CPU_HZ / rate);
        self.dsp_interrupt(0x08);
    }

    pub fn audio_block_done(&mut self) {
        if self.hw.get(0x5036) & 0x8000 != 0 {
            self.start_audio_block();
        }
    }
}
