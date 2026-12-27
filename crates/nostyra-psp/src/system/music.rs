//! Music in ATRAC3 and ATRAC3+, which a program has decoded piece by piece (`sceAtrac3plus`).
//! What the functions give was measured with a program of our own on PPSSPP.
//!
//! A program has a whole file in memory, or it goes on filling a buffer. Blocks lie in it one
//! after the other, up to where no other one fits. The next one is at its beginning then.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::atrac3::{Decoder, Format, SAMPLES};
use crate::atrac3plus;
use crate::console::Console;

const NO_PLACE: u32 = 0x8063_0003;
const NOT_POSSIBLE: u32 = 0x8063_0002;
const IS_BUSY: u32 = 0x8000_0021;
const NO_MEMORY: u32 = 0x8000_0022;
const BAD_CODEC: u32 = 0x8063_0004;
const BAD_ID: u32 = 0x8063_0005;
const UNKNOWN_FORMAT: u32 = 0x8063_0006;
const OTHER_FORMAT: u32 = 0x8063_0007;
const BAD_DATA: u32 = 0x8063_0008;
const HAS_EVERYTHING: u32 = 0x8063_0009;
const NOTHING_SET: u32 = 0x8063_0010;
const TOO_LITTLE: u32 = 0x8063_0011;
const NO_SECOND_BUFFER: u32 = 0x8063_0022;
const MORE_THAN_ROOM: u32 = 0x8063_0013;
const BAD_SAMPLE: u32 = 0x8063_0015;
const TOO_LITTLE_AFTER_RESET: u32 = 0x8063_0016;
const TOO_MUCH: u32 = 0x8063_0018;
const NOT_SINGLE: u32 = 0x8063_0019;
const NO_LOOP: u32 = 0x8063_0021;
const EMPTY: u32 = 0x8063_0023;
const IS_OVER: u32 = 0x8063_0024;

/// As in `sceAtracGetAtracID`.
const PLUS: u32 = 0x1000;
const NORMAL: u32 = 0x1001;
/// Pieces of music at once.
const PLACES: usize = 6;
/// How many of them are for ATRAC3+ and for ATRAC3, until the program wants others.
pub const USUAL_PLACES: [u32; 2] = [2, 2];
/// Nothing in a file, and no buffer, is larger.
const MOST: u32 = 1 << 28;
const MOST_BLOCK: u32 = 0x2000;
/// No piece has more samples: that is six hours.
const MOST_SAMPLES: u32 = 1 << 30;

/// What the number of blocks that are left can say as well.
const ALL_IN_MEMORY: i32 = -1;
const NOTHING_TO_ADD: i32 = -2;

/// What the head of a file says. All places are counted from the beginning of the file.
#[derive(Clone, Copy, Default)]
struct Song {
    is_plus: bool,
    format: Format,
    sides: u32,
    /// Bits per second, in thousands.
    speed: u32,
    /// Where the blocks are.
    data: u32,
    end: u32,
    /// Samples that are heard, and what is before the first one.
    length: u32,
    before: u32,
    has_loop: bool,
    /// The first sample of the loop, and the last one.
    repeat: [u32; 2],
}

nostyra_core_kit::state_fields!(Song: is_plus, format, sides, speed, data, end, length, before, has_loop,
    repeat);

impl Song {
    /// Samples of a side in a block.
    fn step(&self) -> u32 {
        if self.is_plus {
            atrac3plus::SAMPLES as u32
        } else {
            SAMPLES as u32
        }
    }

    /// Samples that a decoder is late, which are in no file.
    fn delay(&self) -> u32 {
        if self.is_plus {
            368
        } else {
            69
        }
    }

    fn blocks(&self) -> u32 {
        (self.end - self.data) / self.format.block.max(1)
    }

    /// The block with this sample, and where it is in there.
    fn place(&self, sample: u32) -> [u32; 2] {
        let at = sample + self.before + self.delay();
        [at / self.step(), at % self.step()]
    }

    /// The block to begin with, so that the one with this sample sounds as it should.
    fn first_block(&self, sample: u32) -> u32 {
        ((sample + self.before) / self.step()).saturating_sub(1)
    }

    fn offset(&self, block: u32) -> u32 {
        self.data + block * self.format.block
    }

    /// Where the last block of the loop ends.
    fn loop_end(&self) -> u32 {
        self.offset(self.place(self.repeat[1])[0] + 1).min(self.end)
    }

    fn is_sane(&self) -> bool {
        let block = self.format.block;
        (8..=MOST_BLOCK).contains(&block)
            && (self.is_plus || self.format.is_known())
            && self.data <= self.end
            && self.end <= MOST
            && self.before <= 0x1_0000
            && (1..=MOST_SAMPLES).contains(&self.length)
            && self.place(self.length - 1)[0] < self.blocks()
            && self.repeat[0] <= self.repeat[1]
            && self.repeat[1] < self.length
    }

    /// Reads the head of a file.
    fn read(file: &[u8]) -> Result<Self, u32> {
        let word = |at: usize| {
            let bytes = file.get(at..)?.first_chunk()?;
            Some(u32::from_le_bytes(*bytes))
        };
        let half = |at: usize| word(at).map(|word| word & 0xFFFF);
        if file.get(..4) != Some(b"RIFF") || file.get(8..12) != Some(b"WAVE") {
            return Err(UNKNOWN_FORMAT);
        }
        let mut song = Self::default();
        let (mut length, mut repeat) = (None, None);
        let mut at = 12;
        loop {
            let name = file.get(at..at + 4).ok_or(BAD_DATA)?;
            let size = word(at + 4).ok_or(BAD_DATA)?.min(MOST);
            let body = at + 8;
            match name {
                b"fmt " => {
                    song.is_plus = match half(body) {
                        Some(0x0270) => false,
                        Some(0xFFFE) => true,
                        _ => return Err(UNKNOWN_FORMAT),
                    };
                    let field = |place: usize| half(body + place).ok_or(BAD_DATA);
                    song.sides = field(2)?;
                    song.speed = word(body + 8).ok_or(BAD_DATA)? / 125;
                    song.format = Format {
                        block: field(12)?,
                        is_shared: !song.is_plus && song.sides == 2 && field(24)? != 0,
                        is_single: song.sides == 1,
                    };
                }
                b"fact" => {
                    length = word(body);
                    song.before = if size >= 8 { word(body + 4) } else { None }.unwrap_or(0);
                }
                b"smpl" if word(body + 28).is_some_and(|loops| loops > 0) => {
                    repeat = word(body + 44).zip(word(body + 48));
                }
                b"data" => {
                    song.data = body as u32;
                    song.end = song.data + size;
                    break;
                }
                _ => {}
            }
            at = body + size as usize + size as usize % 2;
        }
        let block = song.format.block;
        if !(1..=2).contains(&song.sides) || !(8..=MOST_BLOCK).contains(&block) {
            return Err(BAD_DATA);
        }
        if !song.is_plus && !song.format.is_known() {
            return Err(NOT_POSSIBLE);
        }
        // Only whole blocks count, and samples that are in them.
        song.end = song.offset(song.blocks());
        if song.before > 0x1_0000 || song.end > MOST {
            return Err(BAD_DATA);
        }
        let before = song.before + song.delay();
        let most = song.blocks().saturating_mul(song.step());
        let most = most.min(MOST_SAMPLES).saturating_sub(before);
        song.length = length.unwrap_or(most).min(most);
        if let Some(repeat) = repeat {
            let repeat = [repeat.0, repeat.1].map(|sample| sample.saturating_sub(song.before));
            song.has_loop = repeat[0] <= repeat[1] && repeat[1] < song.length;
            if song.has_loop {
                song.repeat = repeat;
            }
        }
        if song.is_sane() {
            Ok(song)
        } else {
            Err(BAD_DATA)
        }
    }
}

/// The part of a file that is in a program's buffer.
#[derive(Clone, Copy, Default)]
struct Buffer {
    address: u32,
    size: u32,
    /// It has the whole file, each byte at its place.
    is_whole: bool,
    /// Where the next block is, and where blocks end in this turn. Both are counted from
    /// the beginning of the buffer.
    at: u32,
    turn: u32,
    /// Bytes there that were not decoded.
    left: u32,
    /// Where the next bytes go, and where that ends. It is behind the end if a part of a block
    /// is there, whose rest has no room: that part has to go to the beginning, but the first
    /// block is still needed there.
    to: u32,
    to_turn: u32,
    /// Where they are in the file.
    from: u32,
    /// Times that the loop begins again in what the buffer has.
    loops: u32,
}

nostyra_core_kit::state_fields!(Buffer: address, size, is_whole, at, turn, left, to, to_turn, from,
    loops);

impl Buffer {
    /// Bytes that whole blocks take.
    fn whole(&self, block: u32) -> u32 {
        self.size - self.size % block.max(1)
    }

    /// Goes on writing at the beginning when there is no room for another block.
    fn turn_back(&mut self, block: u32) {
        if self.to == self.to_turn {
            (self.to, self.to_turn) = (0, self.whole(block));
        }
    }

    fn free(&self) -> u32 {
        if self.to > self.to_turn {
            0
        } else if self.left > 0 && self.to <= self.at {
            self.at - self.to
        } else {
            self.to_turn - self.to
        }
    }

    fn is_sane(&self) -> bool {
        self.size <= MOST
            && self.left <= self.size
            && self.at <= self.turn
            && self.turn <= self.size
            && self.to <= self.size
            && self.to_turn <= self.size
    }
}

#[derive(Default)]
pub struct Music {
    is_taken: bool,
    /// There is a file.
    is_set: bool,
    song: Song,
    buffer: Buffer,
    /// One of them is at work, whichever the song needs.
    decoder: Decoder,
    plus: Box<atrac3plus::Decoder>,
    /// The next sample, and the next block.
    sample: u32,
    block: u32,
    /// How often the loop is played again, or below 0 for ever.
    loops: i32,
    /// The program gets one side only.
    is_single: bool,
}

impl StateItem for Music {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("is_taken", &mut self.is_taken);
        codec.field("is_set", &mut self.is_set);
        codec.field("song", &mut self.song);
        codec.field("buffer", &mut self.buffer);
        codec.field("decoder", &mut self.decoder);
        codec.field("sample", &mut self.sample);
        codec.field("block", &mut self.block);
        codec.field("loops", &mut self.loops);
        codec.field("is_single", &mut self.is_single);
        codec.later_field(2, "plus", &mut *self.plus);
        let is_sane = || {
            let song = &self.song;
            song.is_sane()
                && self.buffer.is_sane()
                && self.buffer.from <= song.end
                && self.sample <= song.length
                && self.is_near()
        };
        if codec.is_loading() && self.is_set && !is_sane() {
            self.is_set = false;
        }
    }
}

pub type Player = [Music; PLACES];

impl Music {
    /// Whether the next block is the one with the next sample, or one of the few before it.
    fn is_near(&self) -> bool {
        const MOST_BEFORE: u32 = 66;
        let [block, _] = self.song.place(self.sample);
        let is_over = self.sample == self.song.length;
        (block.saturating_sub(MOST_BEFORE)..=block + u32::from(is_over)).contains(&self.block)
    }

    /// Whether the loop comes once more after what is in the buffer.
    fn repeats(&self) -> bool {
        let song = &self.song;
        let more = self.loops < 0 || self.loops > self.buffer.loops as i32;
        song.has_loop && more && song.place(self.sample)[0] <= song.place(song.repeat[1])[0]
    }

    /// Whether the program can add more: up to which place of the file, if it can.
    fn wanted(&self) -> Option<u32> {
        let (song, buffer) = (&self.song, &self.buffer);
        let end = if self.repeats() && buffer.from < song.loop_end() {
            song.loop_end()
        } else {
            song.end
        };
        (!buffer.is_whole && buffer.from < end).then_some(end)
    }

    /// What the program can add now, and where it comes from.
    fn room(&self) -> u32 {
        let end = self.wanted().unwrap_or(self.buffer.from);
        self.buffer.free().min(end - self.buffer.from)
    }

    /// The buffer has got so many bytes.
    fn add(&mut self, size: u32) {
        let song = self.song;
        let buffer = &mut self.buffer;
        buffer.left += size;
        buffer.to += size;
        buffer.from += size;
        buffer.turn_back(song.format.block);
        self.begin_loop();
    }

    /// Asks for the beginning of the loop if its end is in the buffer. What is there behind
    /// the end, from before anybody knew that there is a loop to play, does not count any more.
    fn begin_loop(&mut self) {
        let song = self.song;
        let repeats = self.repeats();
        let buffer = &mut self.buffer;
        let Some(behind) = buffer.from.checked_sub(song.loop_end()) else {
            return;
        };
        if buffer.is_whole || !repeats || behind > buffer.left {
            return;
        }
        buffer.left -= behind;
        if behind <= buffer.to {
            buffer.to -= behind;
        } else {
            // Back into the turn in which blocks are read.
            buffer.to = (buffer.turn + buffer.to).saturating_sub(behind);
            buffer.to_turn = buffer.turn;
        }
        buffer.turn_back(song.format.block);
        buffer.from = song.offset(song.first_block(song.repeat[0]));
        buffer.loops += 1;
    }

    /// Blocks that are left.
    fn rest(&self) -> i32 {
        if self.buffer.is_whole {
            ALL_IN_MEMORY
        } else if self.wanted().is_none() {
            NOTHING_TO_ADD
        } else {
            (self.buffer.left / self.song.format.block) as i32
        }
    }

    /// The address of the next block, if it is there.
    fn next_block(&mut self) -> Option<u32> {
        let size = self.song.format.block;
        let buffer = &mut self.buffer;
        let at = if buffer.is_whole {
            self.song.offset(self.block)
        } else {
            if buffer.left < size {
                return None;
            }
            let at = buffer.at;
            buffer.at += size;
            buffer.left -= size;
            // At once: what is free is counted from there.
            if buffer.at + size > buffer.turn {
                (buffer.at, buffer.turn) = (0, buffer.whole(size));
            }
            at
        };
        self.block += 1;
        Some(buffer.address.wrapping_add(at))
    }

    /// Decodes blocks that are not heard, before the one with the next sample.
    fn catch_up(&mut self, c: &mut Console) {
        while self.block < self.song.place(self.sample)[0] {
            if self.decode(c).is_none() {
                break;
            }
        }
    }

    fn decode(&mut self, c: &mut Console) -> Option<Vec<[i16; 2]>> {
        let address = self.next_block()?;
        c.spend(4 * self.song.step());
        let mut block = vec![0; self.song.format.block as usize];
        c.copy_bytes(address, &mut block);
        self.move_part(c);
        let format = self.song.format;
        // One that cannot be read is silent, and the music goes on.
        Some(if self.song.is_plus {
            self.plus.decode(format.is_single, &block).1.to_vec()
        } else {
            self.decoder.decode(format, &block).1.to_vec()
        })
    }

    /// Moves the part of a block behind the end of the first turn to the beginning, once there
    /// is room for it.
    fn move_part(&mut self, c: &mut Console) {
        let buffer = &mut self.buffer;
        let part = buffer.to.saturating_sub(buffer.to_turn);
        let is_free = part <= buffer.at || buffer.left <= part;
        if buffer.is_whole || part == 0 || !is_free {
            return;
        }
        let bytes = c.read_bytes(buffer.address.wrapping_add(buffer.to_turn), part as usize);
        c.write_bytes(buffer.address, &bytes);
        (buffer.to, buffer.to_turn) = (part, buffer.whole(self.song.format.block));
    }

    /// Goes to a sample. The buffer is ready for that.
    fn go_to(&mut self, sample: u32, c: &mut Console) {
        self.sample = sample;
        self.block = self.song.first_block(sample);
        self.catch_up(c);
    }

    /// Samples that the next block has.
    fn next_length(&self) -> u32 {
        let [_, before] = self.song.place(self.sample);
        (self.song.step() - before).min(self.song.length - self.sample)
    }

    /// The next samples.
    fn play(&mut self, c: &mut Console) -> Result<Vec<[i16; 2]>, u32> {
        if self.sample >= self.song.length {
            return Err(IS_OVER);
        }
        self.catch_up(c);
        let song = self.song;
        let [block, before] = song.place(self.sample);
        if self.block != block {
            return Err(EMPTY);
        }
        let samples = self.decode(c).ok_or(EMPTY)?;
        let length = self.next_length();
        self.sample += length;
        let is_last = song.has_loop && block == song.place(song.repeat[1])[0];
        let repeats = if self.buffer.is_whole {
            self.loops != 0
        } else {
            // What the program has added already is the beginning of the loop.
            self.buffer.loops > 0
        };
        if is_last && repeats {
            self.loops -= i32::from(self.loops > 0);
            self.buffer.loops = self.buffer.loops.saturating_sub(1);
            self.go_to(song.repeat[0], c);
        }
        Ok(samples
            .into_iter()
            .skip(before as usize)
            .take(length as usize)
            .collect())
    }

    /// Takes a file, of which `given` bytes are in memory.
    fn set(&mut self, c: &mut Console, song: Song, address: u32, given: u32, size: u32) {
        let size = size.min(MOST);
        let block = song.format.block;
        let given = given.min(size).min(song.end);
        // In the first turn the head of the file is before the blocks.
        let turn = size.max(song.data) - (size.max(song.data) - song.data) % block;
        *self = Self {
            is_taken: true,
            is_set: true,
            song,
            buffer: Buffer {
                address,
                size,
                is_whole: given == song.end,
                at: song.data,
                turn,
                left: given.saturating_sub(song.data),
                to: given,
                to_turn: turn,
                from: given,
                loops: 0,
            },
            ..Self::default()
        };
        self.buffer.turn_back(block);
        self.move_part(c);
        // The buffer begins with the first block, whatever is before the first sample.
        self.catch_up(c);
    }
}

/// What a program has read of a file, and looks at.
const HEAD: u32 = 0x4000;

impl Console {
    /// The piece of music with the number in the first argument.
    fn music(&mut self) -> Result<&mut Music, u32> {
        let number = self.a(0) as usize;
        let music = self.kernel.music.get_mut(number).ok_or(BAD_ID)?;
        match (music.is_taken, music.is_set) {
            (true, true) => Ok(music),
            (true, false) => Err(NOTHING_SET),
            _ => Err(BAD_ID),
        }
    }

    /// Writes words, or gives an error.
    fn tell<const N: usize>(&mut self, words: Result<[u32; N], u32>, from: usize) -> u32 {
        let words = match words {
            Ok(words) => words,
            Err(error) => return error,
        };
        for (i, word) in words.into_iter().enumerate() {
            let to = self.a(from + i);
            if to != 0 {
                self.write_word(to, word);
            }
        }
        0
    }

    /// Takes a file for the piece with this number, or for a new one.
    fn set_music(&mut self, number: Option<u32>, address: u32, given: u32, size: u32) -> u32 {
        if address == 0 {
            return super::errors::ILLEGAL_ADDRESS;
        }
        if given > size {
            return MORE_THAN_ROOM;
        }
        if given < 12 {
            return TOO_LITTLE;
        }
        let head = self.read_bytes(address, given.min(HEAD) as usize);
        let song = match Song::read(&head) {
            Ok(song) => song,
            Err(error) => return error,
        };
        if given < song.offset(1) {
            return TOO_LITTLE;
        }
        let number = match number {
            Some(number) if self.places(song.is_plus).contains(&(number as usize)) => {
                number as usize
            }
            Some(_) => return OTHER_FORMAT,
            None => match self.free_place(song.is_plus) {
                Some(number) => number,
                None => return NO_PLACE,
            },
        };
        let mut music = std::mem::take(&mut self.kernel.music[number]);
        music.set(self, song, address, given, size);
        self.kernel.music[number] = music;
        number as u32
    }

    /// The numbers of pieces in ATRAC3+, or in ATRAC3.
    fn places(&self, is_plus: bool) -> std::ops::Range<usize> {
        let [plus, normal] = self.kernel.music_places.map(|count| count as usize);
        let plus = plus.min(PLACES);
        if is_plus {
            0..plus
        } else {
            plus..plus.saturating_add(normal).min(PLACES)
        }
    }

    fn free_place(&self, is_plus: bool) -> Option<usize> {
        self.places(is_plus)
            .find(|&i| !self.kernel.music[i].is_taken)
    }
}

/// `sceAtracReinit`: how many pieces of ATRAC3 and of ATRAC3+ there can be. One in ATRAC3+
/// needs twice as much, and they get theirs first.
pub fn share_out(c: &mut Console) -> u32 {
    let (normal, plus) = (c.a(0), c.a(1));
    if c.kernel.music.iter().any(|music| music.is_taken) {
        return IS_BUSY;
    }
    let most = PLACES as u32;
    let plus_places = plus.min(most / 2);
    let places = [plus_places, normal.min(most - 2 * plus_places)];
    c.kernel.music_places = places;
    if places == [plus, normal] {
        0
    } else {
        NO_MEMORY
    }
}

pub fn take(c: &mut Console) -> u32 {
    let kind = c.a(0);
    if ![PLUS, NORMAL].contains(&kind) {
        return BAD_CODEC;
    }
    let Some(number) = c.free_place(kind == PLUS) else {
        return NO_PLACE;
    };
    c.kernel.music[number].is_taken = true;
    number as u32
}

pub fn release(c: &mut Console) -> u32 {
    let number = c.a(0) as usize;
    match c.kernel.music.get_mut(number) {
        Some(music) if music.is_taken => {
            *music = Music::default();
            0
        }
        _ => BAD_ID,
    }
}

/// `sceAtracSetData`: the buffer is full.
pub fn set(c: &mut Console) -> u32 {
    set_old(c, c.a(2), c.a(2))
}

pub fn set_halfway(c: &mut Console) -> u32 {
    set_old(c, c.a(2), c.a(3))
}

fn set_old(c: &mut Console, given: u32, size: u32) -> u32 {
    let number = c.a(0);
    let music = c.kernel.music.get(number as usize);
    if !music.is_some_and(|music| music.is_taken) {
        return BAD_ID;
    }
    match c.set_music(Some(number), c.a(1), given, size) {
        error if error as i32 >= 0 => 0,
        error => error,
    }
}

pub fn set_new(c: &mut Console) -> u32 {
    c.set_music(None, c.a(0), c.a(1), c.a(1))
}

pub fn set_new_halfway(c: &mut Console) -> u32 {
    c.set_music(None, c.a(0), c.a(1), c.a(2))
}

/// `sceAtracSetMOutData` and the like: the program gets one side only, and there has to be only
/// one.
fn as_single(c: &mut Console, number: Option<u32>, set: fn(&mut Console) -> u32) -> u32 {
    let result = set(c);
    if result as i32 >= 0 {
        let is_new = number.is_none();
        let number = number.unwrap_or(result) as usize;
        if let Some(music) = c.kernel.music.get_mut(number) {
            if music.song.sides != 1 {
                *music = Music {
                    is_taken: !is_new,
                    ..Music::default()
                };
                return NOT_SINGLE;
            }
            music.is_single = true;
        }
    }
    result
}

pub fn set_single(c: &mut Console) -> u32 {
    as_single(c, Some(c.a(0)), set)
}

pub fn set_single_halfway(c: &mut Console) -> u32 {
    as_single(c, Some(c.a(0)), set_halfway)
}

pub fn set_new_single(c: &mut Console) -> u32 {
    as_single(c, None, set_new)
}

pub fn set_new_single_halfway(c: &mut Console) -> u32 {
    as_single(c, None, set_new_halfway)
}

/// How many sides the program gets.
pub fn sides_out(c: &mut Console) -> u32 {
    let words = c.music().map(|music| [if music.is_single { 1 } else { 2 }]);
    c.tell(words, 1)
}

pub fn needs_second_buffer(c: &mut Console) -> u32 {
    c.music().map_or_else(|error| error, |_| 0)
}

pub fn decode(c: &mut Console) -> u32 {
    if let Err(error) = c.music() {
        return error;
    }
    let number = c.a(0) as usize;
    let mut music = std::mem::take(&mut c.kernel.music[number]);
    let result = music.play(c);
    let (is_over, rest) = (music.sample >= music.song.length, music.rest());
    let is_single = music.is_single;
    c.kernel.music[number] = music;
    let [to, count] = [c.a(1), c.a(2)];
    match result {
        Ok(samples) => {
            let length = samples.len() as u32;
            if to != 0 {
                let sides = if is_single { 1 } else { 2 };
                let samples = samples.iter().flat_map(|sample| &sample[..sides]);
                let bytes = samples.flat_map(|side| side.to_le_bytes());
                c.write_bytes(to, &bytes.collect::<Vec<u8>>());
            }
            c.tell(Ok([length, is_over.into(), rest as u32]), 2)
        }
        Err(error) => {
            // They say how many blocks are left only after one was decoded.
            for (to, value) in [(count, 0), (c.a(3), (error == IS_OVER).into())] {
                if to != 0 {
                    c.write_word(to, value);
                }
            }
            error
        }
    }
}

pub fn rest(c: &mut Console) -> u32 {
    let words = c.music().map(|music| [music.rest() as u32]);
    c.tell(words, 1)
}

/// Where to write what comes next, how much, and from where in the file.
pub fn stream(c: &mut Console) -> u32 {
    let words = c.music().map(|music| {
        let buffer = &music.buffer;
        if music.wanted().is_none() {
            return [buffer.address, 0, 0];
        }
        let to = buffer.address.wrapping_add(buffer.to);
        [to, music.room(), buffer.from]
    });
    c.tell(words, 1)
}

pub fn add(c: &mut Console) -> u32 {
    let size = c.a(1);
    let music = match c.music() {
        Ok(music) => music,
        Err(error) => return error,
    };
    if music.wanted().is_none() {
        return HAS_EVERYTHING;
    }
    if size > music.room() {
        return TOO_MUCH;
    }
    music.add(size);
    // The whole file fits, and nothing was written over.
    let buffer = &mut music.buffer;
    let is_file = buffer.to == buffer.from && buffer.loops == 0;
    buffer.is_whole |= is_file && buffer.from == music.song.end;
    0
}

/// Programs that ask are told that they need no second buffer: what is behind a loop comes
/// into the first one as well.
pub fn second_buffer(c: &mut Console) -> u32 {
    match c.music() {
        Ok(_) => NO_SECOND_BUFFER,
        Err(error) => error,
    }
}

/// The next sample.
pub fn position(c: &mut Console) -> u32 {
    let words = c.music().and_then(|music| {
        if music.sample < music.song.length {
            Ok([music.sample])
        } else {
            Err(IS_OVER)
        }
    });
    c.tell(words, 1)
}

/// The last sample, and those of the loop.
pub fn length(c: &mut Console) -> u32 {
    let words = c.music().map(|music| {
        let song = &music.song;
        let [from, to] = if song.has_loop {
            song.repeat
        } else {
            [u32::MAX; 2]
        };
        [song.length - 1, from, to]
    });
    c.tell(words, 1)
}

pub fn sides(c: &mut Console) -> u32 {
    let words = c.music().map(|music| [music.song.sides]);
    c.tell(words, 1)
}

pub fn most_samples(c: &mut Console) -> u32 {
    let words = c.music().map(|music| [music.song.step()]);
    c.tell(words, 1)
}

pub fn next_samples(c: &mut Console) -> u32 {
    let words = c.music().map(|music| [music.next_length()]);
    c.tell(words, 1)
}

pub fn speed(c: &mut Console) -> u32 {
    let words = c.music().map(|music| [music.song.speed]);
    c.tell(words, 1)
}

pub fn loops(c: &mut Console) -> u32 {
    let words = c.music().map(|music| {
        let is_before = music.sample <= music.song.repeat[1];
        let is_on = music.song.has_loop && is_before;
        [music.loops as u32, is_on.into()]
    });
    c.tell(words, 1)
}

pub fn set_loops(c: &mut Console) -> u32 {
    let loops = c.a(1) as i32;
    match c.music() {
        Ok(music) if music.song.has_loop => {
            music.loops = loops;
            music.begin_loop();
            0
        }
        Ok(_) => NO_LOOP,
        Err(error) => error,
    }
}

/// What to put into the buffer to go on at a sample: where, how much at most and at least,
/// and from where in the file. A second buffer is never needed.
pub fn reset_info(c: &mut Console) -> u32 {
    let (sample, to) = (c.a(1), c.a(2));
    let words = match c.music() {
        Ok(music) => {
            let (song, buffer) = (&music.song, &music.buffer);
            if sample >= song.length {
                return BAD_SAMPLE;
            }
            let first = song.first_block(sample);
            let least = (song.place(sample)[0] - first + 1) * song.format.block;
            let from = song.offset(first);
            let most = buffer.whole(song.format.block).min(song.end - from);
            let parts = if buffer.is_whole {
                [0; 3]
            } else {
                [most, least, from]
            };
            let address = buffer.address;
            [address, parts[0], parts[1], parts[2], address, 0, 0, 0]
        }
        Err(error) => return error,
    };
    if to != 0 {
        for (i, word) in words.into_iter().enumerate() {
            c.write_word(to.wrapping_add(4 * i as u32), word);
        }
    }
    0
}

/// Goes on at a sample. The program has put so many bytes into the buffer.
pub fn reset(c: &mut Console) -> u32 {
    let (number, sample, given) = (c.a(0) as usize, c.a(1), c.a(2));
    let music = match c.music() {
        Ok(music) => music,
        Err(error) => return error,
    };
    let song = music.song;
    if sample >= song.length {
        return BAD_SAMPLE;
    }
    if !music.buffer.is_whole {
        let first = song.first_block(sample);
        let least = (song.place(sample)[0] - first + 1) * song.format.block;
        let from = song.offset(first);
        let whole = music.buffer.whole(song.format.block);
        if given < least {
            return TOO_LITTLE_AFTER_RESET;
        }
        if given > whole.min(song.end - from) {
            return MORE_THAN_ROOM;
        }
        music.sample = sample;
        music.buffer = Buffer {
            at: 0,
            turn: whole,
            left: 0,
            to: 0,
            to_turn: whole,
            from,
            loops: 0,
            ..music.buffer
        };
        music.add(given);
    }
    music.decoder = Decoder::default();
    *music.plus = atrac3plus::Decoder::default();
    let mut music = std::mem::take(&mut c.kernel.music[number]);
    music.go_to(sample, c);
    c.kernel.music[number] = music;
    0
}

pub fn error_info(c: &mut Console) -> u32 {
    let words = c.music().map(|_| [0]);
    c.tell(words, 1)
}

#[cfg(test)]
#[path = "music_tests.rs"]
mod tests;
