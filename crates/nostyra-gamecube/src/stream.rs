//! Sound that the drive reads from the disc and sends to the loudspeakers by itself, and
//! the counter of its samples. The commands are those that the library in the games sends.

use crate::console::{Console, Event, CPU_HZ};
use crate::hw::AI;
use nostyra_core_kit::state_fields;

/// Each 32 bytes begin with one byte about the left side and one about the right one,
/// twice, and go on with a byte for each of 28 moments.
const BLOCK: usize = 32;
const MOMENTS: usize = 28;
/// What is read at once.
const PIECE: usize = 256 * BLOCK;
/// The sound output divides the 54 MHz of the picture by 1124 or 1686, so its 48 and 32 kHz
/// are a little faster: recordings beside another emulator drifted by 0.09 % with the round
/// numbers.
pub const CYCLES_AT_48: u64 = CPU_HZ / 54_000_000 * 1124;
pub const CYCLES_AT_32: u64 = CPU_HZ / 54_000_000 * 1686;

/// How the two samples before go into the next one, in 64ths: the four ways of the sound
/// on CD-ROMs.
const FILTERS: [[i32; 2]; 4] = [[0, 0], [60, 0], [115, -52], [98, -55]];

/// Bits of the control register.
mod control {
    pub const PLAYS: u32 = 1;
    pub const AT_48: u32 = 1 << 1;
    pub const CALLS: u32 = 1 << 3;
    /// Nothing happens when the counter arrives.
    pub const QUIET: u32 = 1 << 4;
    pub const COUNT_ANEW: u32 = 1 << 5;
}

#[derive(Default)]
pub struct Stream {
    playing: bool,
    /// Place on the disc and length.
    track: [u32; 2],
    /// The one that comes after.
    next: [u32; 2],
    /// Without this a track without another one after it begins again.
    stops_at_end: bool,
    /// How much of the track was read.
    read: u32,
    /// The two samples before, of both sides.
    before: [[i32; 2]; 2],
    decoded: [[i16; 2]; MOMENTS],
    /// How many of these were heard.
    heard: u32,
    /// Until which sample since the start of the machine it was played.
    until: u64,
    /// The counter, and when it had this value.
    count: u32,
    count_since: u64,
    /// A piece of the disc, and where it is from.
    piece: Vec<u8>,
    piece_at: u32,
}

state_fields!(Stream:
    playing,
    track,
    next,
    stops_at_end,
    read,
    before,
    decoded,
    heard,
    until,
    count,
    count_since,
);

impl Stream {
    fn start(&mut self, track: [u32; 2]) {
        *self = Self {
            playing: true,
            track,
            read: 0,
            before: [[0; 2]; 2],
            heard: MOMENTS as u32,
            next: [0; 2],
            stops_at_end: false,
            piece: std::mem::take(&mut self.piece),
            ..*self
        };
    }

    /// After a state was loaded: a damaged one may have anything in it.
    pub fn bring_into_range(&mut self, now: u64) {
        self.piece.clear();
        // It goes on in every field, of which each has 961 samples at most.
        self.until = self.until.max((now / CYCLES_AT_48).saturating_sub(1000));
        self.count_since = self.count_since.min(now);
        for sample in self.before.iter_mut().flatten() {
            *sample = i32::from(*sample as i16);
        }
    }

    fn decode(&mut self, block: &[u8]) {
        for (side, before) in self.before.iter_mut().enumerate() {
            let [a, b] = FILTERS[usize::from(block[side] >> 4 & 3)];
            let shift = block[side] & 15;
            for (out, byte) in self.decoded.iter_mut().zip(&block[4..]) {
                let step = i32::from((byte >> (4 * side) << 4) as i8) << 8 >> shift;
                let sample = step + ((before[0] * a + before[1] * b + 32) >> 6);
                let sample = sample.clamp(i16::MIN.into(), i16::MAX.into());
                *before = [sample, before[0]];
                out[side] = sample as i16;
            }
        }
    }
}

impl Console {
    /// The next sample, left and right.
    fn stream_sample(&mut self) -> [i16; 2] {
        let stream = &mut self.stream;
        if stream.heard as usize >= MOMENTS {
            let [start, length] = stream.track;
            if stream.read + BLOCK as u32 > length {
                let next = stream.next;
                if next[1] != 0 {
                    stream.start(next);
                } else if stream.stops_at_end || length < BLOCK as u32 {
                    stream.playing = false;
                    return [0; 2];
                } else {
                    stream.start([start, length]);
                }
            }
            let at = stream.track[0].wrapping_add(stream.read);
            let mut inside = at.wrapping_sub(stream.piece_at) as usize;
            if inside + BLOCK > stream.piece.len() {
                stream.piece.resize(PIECE, 0);
                stream.piece_at = at;
                inside = 0;
                // At the disc's very end a piece can be too much.
                let read = match &mut self.disc {
                    Some(disc) => disc
                        .read(at.into(), &mut stream.piece)
                        .or_else(|_| disc.read(at.into(), &mut stream.piece[..BLOCK]))
                        .is_ok(),
                    None => false,
                };
                if !read {
                    stream.piece.fill(0);
                }
            }
            let block: [u8; BLOCK] = std::array::from_fn(|i| stream.piece[inside + i]);
            stream.decode(&block);
            stream.read += BLOCK as u32;
            stream.heard = 0;
        }
        let sample = stream.decoded[stream.heard as usize];
        stream.heard += 1;
        sample
    }

    /// Plays on until now.
    pub fn play_stream(&mut self) {
        let now = self.now() / CYCLES_AT_48;
        if self.stream.playing && self.hw.get32(AI) & control::PLAYS != 0 {
            let [left, right] = [0, 8].map(|bit| self.hw.get32(AI + 4) >> bit & 0xFF);
            for place in self.stream.until..now {
                let sample = self.stream_sample();
                let loud = |sample: i16, volume: u32| i32::from(sample) * volume as i32 / 255;
                let sample = [loud(sample[0], left) as i16, loud(sample[1], right) as i16];
                self.sound.add_stream(place, sample);
            }
        }
        self.stream.until = now;
    }

    /// A command to the drive: its first word, and the other two.
    pub fn stream_command(&mut self, command: u32, at: u32, length: u32) {
        self.play_stream();
        let stream = &mut self.stream;
        match command >> 16 & 0xFF {
            0 if length == 0 => stream.stops_at_end = true,
            0 if stream.playing => stream.next = [at, length],
            0 => stream.start([at, length]),
            _ => stream.playing = false,
        }
    }

    pub fn stream_answer(&mut self, command: u32) -> u32 {
        self.play_stream();
        let stream = &self.stream;
        match command >> 16 & 0xFF {
            0 => stream.playing.into(),
            1 => stream.track[0].wrapping_add(stream.read) >> 2,
            2 => stream.track[0] >> 2,
            _ => stream.track[1],
        }
    }

    fn cycles_per_count(&self) -> u64 {
        if self.hw.get32(AI) & control::AT_48 != 0 {
            CYCLES_AT_48
        } else {
            CYCLES_AT_32
        }
    }

    pub fn stream_count(&self) -> u32 {
        if self.hw.get32(AI) & control::PLAYS == 0 {
            return self.stream.count;
        }
        let gone = self.now().saturating_sub(self.stream.count_since);
        let gone = gone / self.cycles_per_count();
        self.stream.count.wrapping_add(gone as u32)
    }

    pub fn write_stream_control(&mut self, value: u32) {
        self.play_stream();
        self.stream.count = if value & control::COUNT_ANEW != 0 {
            0
        } else {
            self.stream_count()
        };
        self.stream.count_since = self.now();
        let flag = self.hw.get32(AI) & control::CALLS & !value;
        let kept = !(control::COUNT_ANEW | control::CALLS);
        self.hw.set32(AI, value & kept | flag);
        self.await_count();
        self.look_for_interrupts();
    }

    /// The game wants to be called when the counter has the value of the last register.
    pub fn await_count(&mut self) {
        let control = self.hw.get32(AI);
        if control & control::PLAYS == 0 || control & control::QUIET != 0 {
            self.cancel(Event::StreamCount);
            return;
        }
        let left = self.hw.get32(AI + 12).wrapping_sub(self.stream_count());
        // Once it is there, it takes a whole round.
        let left = if left == 0 { 1 << 32 } else { left.into() };
        self.schedule(Event::StreamCount, left * self.cycles_per_count());
    }

    pub fn count_arrived(&mut self) {
        self.hw.set32(AI, self.hw.get32(AI) | control::CALLS);
        self.await_count();
        self.look_for_interrupts();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_has_both_sides() {
        let mut stream = Stream::default();
        let mut block = [0; BLOCK];
        // Left: steps of 1 << 12; right: half of the sample before, and small steps.
        (block[0], block[1]) = (0x00, 0x1C);
        block[4] = 0x11;
        block[5] = 0x0F;
        stream.decode(&block);
        assert_eq!(stream.decoded[..3], [[0x1000, 1], [-0x1000, 1], [0, 1]]);
    }

    #[test]
    fn the_counter_calls() {
        let mut console = Console::new();
        console.hw.set32(AI + 12, 100);
        console.write_stream_control(control::PLAYS | control::AT_48 | control::COUNT_ANEW);
        assert_eq!(console.until(Event::StreamCount), 100 * CYCLES_AT_48);
        console.count_arrived();
        assert_ne!(console.hw.get32(AI) & control::CALLS, 0);
        // A one takes the flag away, and the counter stands still.
        console.write_stream_control(control::CALLS);
        assert_eq!(console.hw.get32(AI), 0);
        assert_eq!(console.until(Event::StreamCount), u64::MAX);
    }
}
