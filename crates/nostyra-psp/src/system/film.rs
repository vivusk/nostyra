//! Films (PSMF): the functions of `sceMpeg`. A program puts packs into a buffer of its own, gets
//! pictures and pieces of sound out of it, and has them decoded.

use nostyra_core_kit::{StateCodec, StateItem};

use super::threads::FILM;
use crate::atrac3plus;
use crate::clock::MICROSECOND;
use crate::console::Console;
use crate::h264::{Decoder, Picture, Trouble};
use crate::memory::RAM;
use crate::packs::{self, Kind, Reader, Unit, MOST_PICTURE, MOST_SOUND, PACK};

// Numbers that PPSSPP gives to a program of our own.
const NO_DATA: u32 = 0x8061_8001;
const NOT_A_FILM: u32 = 0x8061_01FE;
const MEMORY: u32 = 0x1_0000;
const PACKET_MEMORY: u32 = 104 + PACKET;
const SOUND_OUTPUT: u32 = 8192;
const PACKET: u32 = PACK as u32;
/// Numbers of streams in `sceMpegRegistStream`.
const PICTURES: u32 = 0;
const SOUND: u32 = 1;

/// A stream that the program wants to have.
#[derive(Default)]
struct Stream {
    uid: u32,
    channel: u8,
    reader: Reader,
}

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
    pub sound: Box<atrac3plus::Decoder>,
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
        for (stream, kind) in self.streams.iter_mut().zip([Kind::Picture, Kind::Sound]) {
            codec.field("uid", &mut stream.uid);
            codec.field("channel", &mut stream.channel);
            stream.reader.sync(codec, kind);
        }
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
        codec.later_field(2, "sound", &mut *self.sound);
        if codec.is_loading() {
            self.room = self.room.min(MOST_ROOM);
            let first = self.first();
            for stream in &mut self.streams {
                stream.reader.pack = stream.reader.pack.clamp(first, self.given);
            }
        }
    }
}

/// Packets that fit into memory.
const MOST_ROOM: u32 = (RAM / PACK) as u32;

impl Film {
    /// The oldest packet that is still in the buffer.
    fn first(&self) -> u32 {
        self.given.saturating_sub(self.room)
    }

    /// The packet that is needed next. Those before it are used up.
    fn needed(&self) -> u32 {
        let used = self.streams.iter().filter(|stream| stream.uid != 0);
        let packs = used.map(|stream| stream.reader.pack);
        packs.min().unwrap_or(self.first()).min(self.given)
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
        *self.sound = atrac3plus::Decoder::default();
    }

    /// Everything but the buffer.
    fn forget(&mut self) {
        (self.packets, self.given) = (0, 0);
        self.streams = Default::default();
        self.taken = [false; 2];
        self.pictures = Default::default();
        self.decoder = Decoder::default();
        *self.sound = atrac3plus::Decoder::default();
    }
}

pub fn memory(_: &mut Console) -> u32 {
    MEMORY
}

pub fn create(c: &mut Console) -> u32 {
    let (to, data, buffer) = (c.a(0), c.a(1), c.a(3));
    // The handle points to this name (pspmpeg.h).
    c.write_bytes(data, b"LIBMPEG\0");
    c.write_word(to, data);
    if buffer != 0 {
        c.write_word(buffer.wrapping_add(40), to);
    }
    c.kernel.film.forget();
    0
}

pub fn delete(c: &mut Console) -> u32 {
    c.kernel.film.forget();
    0
}

pub fn buffer_memory(c: &mut Console) -> u32 {
    c.a(0).wrapping_mul(PACKET_MEMORY)
}

pub fn create_buffer(c: &mut Console) -> u32 {
    let [to, packets, data, size, callback, argument] = [0, 1, 2, 3, 4, 5].map(|i| c.a(i));
    let end = data.wrapping_add(size);
    let values = [
        packets, 0, 0, 0, PACKET, data, callback, argument, end, 0, 0,
    ];
    for (i, value) in values.into_iter().enumerate() {
        c.write_word(to.wrapping_add(4 * i as u32), value);
    }
    c.kernel.film = Film {
        buffer: to,
        room: packets.min(MOST_ROOM),
        format: FORMAT_8888,
        ..Film::default()
    };
    0
}

/// The head of a film says where its packets begin (at 8), and how many bytes they have (at
/// 12). So it is with all films of a game.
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
    let size = c.read_word(head.wrapping_add(12)).swap_bytes();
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
    let [data, callback, argument] = [20, 24, 28].map(|at| c.read_word(buffer.wrapping_add(at)));
    if count == 0 || callback == 0 {
        return 0;
    }
    c.kernel.film.wanted = count;
    c.call_program(
        callback,
        [data.wrapping_add(at * PACKET), count, argument],
        FILM,
    );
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
    let film = &mut c.kernel.film;
    let stream = &mut film.streams[number as usize];
    if stream.uid == 0 {
        return None;
    }
    let (channel, mut reader) = (stream.channel, std::mem::take(&mut stream.reader));
    let (given, room) = (film.given, film.room.max(1));
    // Without a head nobody knows how long the film is.
    let is_over = film.packets != 0 && given >= film.packets;
    let buffer = film.buffer;
    let data = c.read_word(buffer.wrapping_add(20));
    let mut packs = 0;
    let unit = reader.next((kind, channel), given, is_over, |number| {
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
        c.write_word(to.wrapping_add(4 * i as u32), word as u32);
    }
    c.write_word(to.wrapping_add(20), bytes.len() as u32);
}

/// The program says where a unit's bytes go: the number of a place for pictures, or an address
/// for sound.
pub fn start_unit(c: &mut Console) -> u32 {
    let (place, to) = (c.a(1), c.a(2));
    write_unit(c, to, &Unit::default());
    c.write_word(to.wrapping_add(16), place);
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

/// Sound that is not compressed: nobody has seen it in a film yet.
pub fn next_plain_sound(_: &mut Console) -> u32 {
    NO_DATA
}

/// Which place for pictures a unit has.
fn place(c: &mut Console, unit: u32) -> usize {
    usize::from(c.read_word(unit.wrapping_add(16)) == 2)
}

pub fn next_sound(c: &mut Console) -> u32 {
    let to = c.a(2);
    let Some(unit) = next(c, SOUND, Kind::Sound) else {
        return NO_DATA;
    };
    write_unit(c, to, &unit);
    let place = c.read_word(to.wrapping_add(16));
    c.write_bytes(place, &unit.bytes);
    0
}

/// Formats of pictures.
const FORMAT_5650: u32 = 0;
const FORMAT_5551: u32 = 1;
const FORMAT_4444: u32 = 2;
const FORMAT_8888: u32 = 3;

pub fn set_format(c: &mut Console) -> u32 {
    let format = c.read_word(c.a(1).wrapping_add(4));
    c.kernel.film.format = format.min(FORMAT_8888);
    0
}

/// Red, green and blue, in 1/65,536: from all 256 levels (ITU-T T.871, 7), or from levels
/// between 16 and 235, and 16 and 240 (ITU-R BT.601). The film says which (H.264, E.2.1). A
/// program of ours cannot see what the console makes of it, and PPSSPP always takes the
/// second.
fn colour([y, cb, cr]: [u8; 3], is_full: bool) -> [u32; 3] {
    let (y, cb, cr) = (i32::from(y), i32::from(cb) - 128, i32::from(cr) - 128);
    let (y, [red, green_blue, green_red, blue]) = if is_full {
        (y << 16, [91_881, 22_554, 46_802, 116_130])
    } else {
        ((y - 16) * 76_309, [104_597, 25_675, 53_279, 132_201])
    };
    let y = y + (1 << 15);
    let sums = [
        y + red * cr,
        y - green_blue * cb - green_red * cr,
        y + blue * cb,
    ];
    sums.map(|sum| (sum >> 16).clamp(0, 255) as u32)
}

/// Writes a picture to where the program wants it, `line` pixels from one row to the next.
fn show(c: &mut Console, picture: &Picture, to: u32, line: u32) {
    let [wide, high] = picture.size.map(|blocks| 16 * blocks);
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
            let [r, g, b] = colour([luma, blue[at], red[at]], picture.is_full);
            let pixel = match format {
                FORMAT_5650 => r >> 3 | g >> 2 << 5 | b >> 3 << 11,
                FORMAT_5551 => r >> 3 | g >> 3 << 5 | b >> 3 << 10,
                FORMAT_4444 => r >> 4 | g >> 4 << 4 | b >> 4 << 8,
                _ => r | g << 8 | b << 16,
            };
            row.extend_from_slice(&pixel.to_le_bytes()[..bytes]);
        }
        c.write_bytes(to.wrapping_add(y as u32 * line * bytes as u32), &row);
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
        show(c, decoder.picture(), to, line.min(1024));
        c.kernel.film.decoder = decoder;
    }
    c.write_word(is_ready, has_one.into());
}

/// Decodes what `next_sound` has found. A piece that cannot be read is silent.
pub fn decode_sound(c: &mut Console) -> u32 {
    let (unit, to) = (c.a(1), c.a(2));
    let [place, size] = [16, 20].map(|at| c.read_word(unit.wrapping_add(at)));
    let bytes = c.read_bytes(place, MOST_SOUND.min(size as usize));
    let (is_single, block) = packs::block(&bytes).unwrap_or_default();
    let (_, samples) = c.kernel.film.sound.decode(is_single, block);
    // As much as for music.
    c.spend(4 * atrac3plus::SAMPLES as u32);
    let samples = samples.as_flattened().iter();
    let bytes: Vec<u8> = samples.flat_map(|side| side.to_le_bytes()).collect();
    c.write_bytes(to, &bytes);
    0
}

pub fn register_stream(c: &mut Console) -> u32 {
    let (number, channel) = (c.a(1), c.a(2));
    let uid = c.kernel.new_uid();
    let film = &mut c.kernel.film;
    // It has nothing of what the others have used up.
    let reader = Reader::new(film.needed());
    if let Some(stream) = film.streams.get_mut(number as usize) {
        *stream = Stream {
            uid,
            channel: channel as u8,
            reader,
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
    c.write_word(output, SOUND_OUTPUT);
    0
}

#[cfg(test)]
#[allow(clippy::expect_used)]
#[path = "film_tests.rs"]
pub mod tests;
