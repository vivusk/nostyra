//! Films (PSMF): the functions of `sceMpeg`. A program puts packs into a buffer of its own, gets
//! pictures and pieces of sound out of it, and has them decoded.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use super::threads::FILM;
use crate::clock::MICROSECOND;
use crate::console::Console;
use crate::h264::{Decoder, Picture, Trouble};
use crate::memory::RAM;
use crate::packs::{Kind, Reader, Unit, MOST_PICTURE, MOST_SOUND, PACK};

const NO_DATA: u32 = 0x8061_8001;
const NOT_A_FILM: u32 = 0x8061_FE00 | 0x01FE;
const PACKET: u32 = PACK as u32;
/// Numbers of streams in `sceMpegRegistStream`.
const PICTURES: u32 = 0;
const SOUND: u32 = 1;

/// A stream that the program wants to have.
#[derive(Clone, Copy, Default)]
struct Stream {
    uid: u32,
    channel: u8,
    reader: Reader,
}

state_fields!(Stream: uid, channel, reader);

/// The film that is open.
#[derive(Default)]
pub struct Film {
    /// Packets in the file, and those that the program has read already.
    packets: u32,
    given: u32,
    /// The program's buffer for packets, its size in packets, and how many it reads now.
    buffer: u32,
    room: u32,
    wanted: u32,
    /// The format of pictures as in `SceMpegAvcMode`.
    format: u32,
    /// By their number, pictures first.
    streams: [Stream; 2],
    /// Which places for pictures the program has, and what is in them until it is decoded.
    taken: [bool; 2],
    pictures: [Vec<u8>; 2],
    decoder: Decoder,
    /// The player knows that something cannot be shown. Not in a state.
    is_told: bool,
}

impl StateItem for Film {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("packets", &mut self.packets);
        codec.field("given", &mut self.given);
        codec.field("buffer", &mut self.buffer);
        codec.field("room", &mut self.room);
        codec.field("wanted", &mut self.wanted);
        codec.field("format", &mut self.format);
        codec.field("streams", &mut self.streams);
        codec.field("taken", &mut self.taken);
        for picture in &mut self.pictures {
            let mut size = picture.len() as u32;
            codec.field("size", &mut size);
            // A state always has the same size.
            picture.resize(MOST_PICTURE, 0);
            codec.bytes(picture);
            picture.truncate(size as usize);
        }
        self.decoder.sync(codec);
        if codec.is_loading() {
            self.room = self.room.min(MOST_ROOM);
        }
    }
}

/// Packets that fit into memory.
const MOST_ROOM: u32 = (RAM / PACK) as u32;

impl Film {
    /// The packet that is needed next. Those before it are used up.
    fn needed(&self) -> u32 {
        let used = self.streams.iter().filter(|stream| stream.uid != 0);
        let packs = used.map(|stream| stream.reader.pack);
        packs.min().unwrap_or(self.given).min(self.given)
    }

    fn free(&self) -> u32 {
        self.room.saturating_sub(self.given - self.needed())
    }

    /// Nothing that was read is of use any more.
    fn flush(&mut self) {
        self.given = 0;
        for stream in &mut self.streams {
            stream.reader = Reader::default();
        }
    }
}

pub fn memory(_: &mut Console) -> u32 {
    0x1_0000
}

pub fn create(c: &mut Console) -> u32 {
    let (to, data, buffer) = (c.a(0), c.a(1), c.a(3));
    c.write_word(to, data + 0x30);
    if buffer != 0 {
        c.write_word(buffer + 40, to);
    }
    0
}

pub fn buffer_memory(c: &mut Console) -> u32 {
    c.a(0).wrapping_mul(104 + PACKET)
}

pub fn create_buffer(c: &mut Console) -> u32 {
    let [to, packets, data, size, callback, argument] = [0, 1, 2, 3, 4, 5].map(|i| c.a(i));
    let end = data.wrapping_add(size);
    let values = [
        packets, 0, 0, packets, PACKET, data, callback, argument, end, 0, 0,
    ];
    for (i, value) in values.into_iter().enumerate() {
        c.write_word(to + 4 * i as u32, value);
    }
    c.kernel.film = Film {
        buffer: to,
        room: packets.min(MOST_ROOM),
        format: FORMAT_8888,
        ..Film::default()
    };
    0
}

/// The head of a film says where its packets begin, and how many bytes they have.
pub fn offset(c: &mut Console) -> u32 {
    let (head, to) = (c.a(1), c.a(2));
    let head = c.read_bytes(head, 128);
    let number = |at: usize, size: usize| {
        let bytes = head[at..at + size].iter();
        bytes.fold(0_u64, |all, &byte| all << 8 | u64::from(byte))
    };
    if !head.starts_with(b"PSMF") {
        c.write_word(to, 0);
        return NOT_A_FILM;
    }
    let film = &mut c.kernel.film;
    film.packets = number(12, 4) as u32 / PACKET;
    film.flush();
    film.decoder = Decoder::default();
    c.write_word(to, number(8, 4) as u32);
    0
}

pub fn size(c: &mut Console) -> u32 {
    let (head, to) = (c.a(0), c.a(1));
    let size = c.read_word(head + 12).swap_bytes();
    c.write_word(to, size);
    0
}

pub fn room(c: &mut Console) -> u32 {
    c.kernel.film.free()
}

/// Lets the program's own function read packets into the buffer.
pub fn put(c: &mut Console) -> u32 {
    let (buffer, wanted, free) = (c.a(0), c.a(1), c.a(2));
    let film = &mut c.kernel.film;
    // Up to the end of the buffer, where it begins again.
    let at = film.given % film.room.max(1);
    let count = wanted.min(free).min(film.free()).min(film.room - at);
    let [data, callback, argument] = [20, 24, 28].map(|at| c.read_word(buffer + at));
    if count == 0 || callback == 0 {
        return 0;
    }
    c.kernel.film.wanted = count;
    c.call_program(callback, [data + at * PACKET, count, argument], FILM);
    0
}

/// The function has read so many packets.
pub fn has_read(c: &mut Console, count: u32) {
    let film = &mut c.kernel.film;
    let most = std::mem::take(&mut film.wanted);
    if count as i32 > 0 {
        film.given = film.given.saturating_add(count.min(most));
    }
}

pub fn flush(c: &mut Console) -> u32 {
    c.kernel.film.flush();
    0
}

pub fn flush_decoder(c: &mut Console) -> u32 {
    c.kernel.film.decoder = Decoder::default();
    0
}

/// The next unit of a stream, whose number is in the second argument.
fn next(c: &mut Console, number: u32, kind: Kind) -> Option<Unit> {
    let film = &c.kernel.film;
    let stream = film.streams[number as usize];
    let (given, room) = (film.given, film.room.max(1));
    // When the buffer is full of it, nothing more can come.
    let is_over = given >= film.packets || given.saturating_sub(stream.reader.pack) >= room;
    let mut reader = stream.reader;
    if stream.uid == 0 || reader.pack >= given {
        return None;
    }
    let data = c.read_word(film.buffer + 20);
    let mut packs = 0;
    let unit = reader.next((kind, stream.channel), given, is_over, |number| {
        packs += 1;
        c.read_bytes(data.wrapping_add(number % room * PACKET), PACK)
    });
    c.spend(packs * PACKET);
    c.kernel.film.streams[number as usize].reader = reader;
    unit
}

/// Tells the program about a unit (`SceMpegAu`).
fn write_unit(c: &mut Console, to: u32, unit: &Unit) {
    let Unit {
        bytes,
        time,
        decoded,
    } = unit;
    let words = [time >> 32, *time, decoded >> 32, *decoded];
    for (i, word) in words.into_iter().enumerate() {
        c.write_word(to + 4 * i as u32, word as u32);
    }
    c.write_word(to + 20, bytes.len() as u32);
}

/// The program says where a unit's bytes go: the number of a place for pictures, or an address
/// for sound.
pub fn start_unit(c: &mut Console) -> u32 {
    let (place, to) = (c.a(1), c.a(2));
    // Nothing is known about it yet.
    c.fill(to, 16, 0xFF);
    c.write_word(to + 16, place);
    c.write_word(to + 20, 0);
    0
}

pub fn next_picture(c: &mut Console) -> u32 {
    let to = c.a(2);
    let Some(unit) = next(c, PICTURES, Kind::Picture) else {
        return NO_DATA;
    };
    write_unit(c, to, &unit);
    let place = place(c, to);
    c.kernel.film.pictures[place] = unit.bytes;
    0
}

/// Which place for pictures a unit has.
fn place(c: &mut Console, unit: u32) -> usize {
    usize::from(c.read_word(unit + 16) == 2)
}

pub fn next_sound(c: &mut Console) -> u32 {
    let to = c.a(2);
    let Some(unit) = next(c, SOUND, Kind::Sound) else {
        return NO_DATA;
    };
    write_unit(c, to, &unit);
    let place = c.read_word(to + 16);
    c.write_bytes(place, &unit.bytes);
    0
}

/// Formats of pictures.
const FORMAT_5650: u32 = 0;
const FORMAT_5551: u32 = 1;
const FORMAT_4444: u32 = 2;
const FORMAT_8888: u32 = 3;

pub fn set_format(c: &mut Console) -> u32 {
    let format = c.read_word(c.a(1) + 4);
    c.kernel.film.format = format.min(FORMAT_8888);
    0
}

/// Red, green and blue (ITU-T T.871, 7), in 1/65,536.
fn colour(y: u8, cb: u8, cr: u8) -> [u32; 3] {
    let y = (i32::from(y) << 16) + (1 << 15);
    let (cb, cr) = (i32::from(cb) - 128, i32::from(cr) - 128);
    let sums = [
        y + 91_881 * cr,
        y - 22_554 * cb - 46_802 * cr,
        y + 116_130 * cb,
    ];
    sums.map(|sum| (sum >> 16).clamp(0, 255) as u32)
}

/// Writes a picture to where the program wants it, `line` pixels from one row to the next.
fn show(c: &mut Console, picture: &Picture, size: [usize; 2], to: u32, line: u32) {
    let [wide, high] = size.map(|blocks| 16 * blocks);
    let format = c.kernel.film.format;
    let bytes = if format == FORMAT_8888 { 4 } else { 2 };
    let shown = wide.min(line as usize);
    let mut row = Vec::with_capacity(4 * shown);
    let [luma, blue, red] = &picture.planes;
    for y in 0..high {
        row.clear();
        let luma = luma[y * wide..].iter().take(shown);
        for (x, &luma) in luma.enumerate() {
            let at = y / 2 * (wide / 2) + x / 2;
            let [r, g, b] = colour(luma, blue[at], red[at]);
            let pixel = match format {
                FORMAT_5650 => r >> 3 | g >> 2 << 5 | b >> 3 << 11,
                FORMAT_5551 => r >> 3 | g >> 3 << 5 | b >> 3 << 10,
                FORMAT_4444 => r >> 4 | g >> 4 << 4 | b >> 4 << 8,
                _ => r | g << 8 | b << 16,
            };
            row.extend_from_slice(&pixel.to_le_bytes()[..bytes]);
        }
        c.write_bytes(to + (y as u32 * line).wrapping_mul(bytes as u32), &row);
    }
}

/// Decodes what `next_picture` has found. The program gets a picture as soon as nothing can come
/// before it any more, and until then a 0 for that.
pub fn decode_picture(c: &mut Console) -> u32 {
    let (unit, line, to, is_ready) = (c.a(1), c.a(2), c.a(3), c.a(4));
    let place = place(c, unit);
    let film = &mut c.kernel.film;
    let bytes = std::mem::take(&mut film.pictures[place]);
    let found = film.decoder.decode(&bytes);
    if let Some(Trouble::Unsupported(what)) = found.trouble {
        if !std::mem::replace(&mut film.is_told, true) {
            let text = format!("This film cannot be shown as it should be: {what}");
            c.say(&text);
            c.message.get_or_insert(text);
        }
    }
    write_picture(c, found.has_picture, to, line, is_ready);
    c.delay(DECODING, 0)
}

/// An estimate: the program has to be ready with everything 30 times per second.
const DECODING: u64 = 5000 * MICROSECOND;

pub fn end_pictures(c: &mut Console) -> u32 {
    let (line, to, is_ready) = (c.a(1), c.a(2), c.a(3));
    let has_one = c.kernel.film.decoder.end();
    write_picture(c, has_one, to, line, is_ready);
    0
}

fn write_picture(c: &mut Console, has_one: bool, to: u32, line: u32, is_ready: u32) {
    if has_one {
        let to = c.read_word(to);
        let decoder = std::mem::take(&mut c.kernel.film.decoder);
        show(c, decoder.picture(), decoder.size(), to, line.min(1024));
        c.kernel.film.decoder = decoder;
    }
    c.write_word(is_ready, has_one.into());
}

pub fn decode_sound(c: &mut Console) -> u32 {
    c.fill(c.a(2), 8192, 0);
    0
}

pub fn register_stream(c: &mut Console) -> u32 {
    let (number, channel) = (c.a(1), c.a(2));
    let uid = c.kernel.new_uid();
    if let Some(stream) = c.kernel.film.streams.get_mut(number as usize) {
        *stream = Stream {
            uid,
            channel: channel as u8,
            ..Stream::default()
        };
    }
    uid
}

pub fn drop_stream(c: &mut Console) -> u32 {
    let uid = c.a(1);
    for stream in &mut c.kernel.film.streams {
        if stream.uid == uid {
            *stream = Stream::default();
        }
    }
    0
}

/// Places for pictures have numbers. There are two.
pub fn picture_buffer(c: &mut Console) -> u32 {
    let taken = &mut c.kernel.film.taken;
    match taken.iter().position(|is_taken| !is_taken) {
        Some(free) => {
            taken[free] = true;
            free as u32 + 1
        }
        None => 0,
    }
}

pub fn free_picture_buffer(c: &mut Console) -> u32 {
    let place = (c.a(1) as usize).wrapping_sub(1);
    if let Some(is_taken) = c.kernel.film.taken.get_mut(place) {
        *is_taken = false;
    }
    0
}

pub fn sound_sizes(c: &mut Console) -> u32 {
    let (size, output) = (c.a(1), c.a(2));
    c.write_word(size, MOST_SOUND as u32);
    c.write_word(output, 8192);
    0
}

#[cfg(test)]
#[allow(clippy::expect_used)]
#[path = "film_tests.rs"]
mod tests;
