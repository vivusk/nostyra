//! Films (PSMF). They are not decoded yet: programs get black pictures and silence, one after
//! the other, for as long as the film takes, so that they go on as they should.

use nostyra_core_kit::state_fields;

use super::threads::FILM;
use crate::clock::MICROSECOND;
use crate::console::Console;

const NO_DATA: u32 = 0x8061_8001;
const NOT_A_FILM: u32 = 0x8061_FE00 | 0x01FE;
const PACKET: u32 = 2048;
/// Between two pictures, and two pieces of sound, in 1/90,000 seconds.
const PICTURE_TIME: u64 = 3003;
const SOUND_TIME: u64 = 4180;

/// The film that is open.
#[derive(Clone, Copy, Default)]
pub struct Film {
    /// Packets in the file, and those that the program has read already.
    pub packets: u32,
    pub given: u32,
    /// Pictures and pieces of sound that the program has got.
    pub pictures: u32,
    pub sounds: u32,
    pub first_time: u64,
    pub last_time: u64,
    /// The program's buffer for packets, and its size in packets.
    pub buffer: u32,
    pub room: u32,
}

state_fields!(Film: packets, given, pictures, sounds, first_time, last_time, buffer, room);

impl Film {
    /// How many packets have to be there for a moment of the film.
    fn needed(&self, time: u64) -> u32 {
        let length = self.last_time.saturating_sub(self.first_time).max(1);
        (u64::from(self.packets) * time.min(length)).div_ceil(length) as u32
    }

    /// Packets in the buffer that are not used up.
    fn waiting(&self) -> u32 {
        let pictures = self.needed(u64::from(self.pictures) * PICTURE_TIME);
        let sounds = self.needed(u64::from(self.sounds) * SOUND_TIME);
        self.given.saturating_sub(pictures.min(sounds))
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
        room: packets,
        ..Film::default()
    };
    0
}

/// The head of a film says where its packets begin, how many bytes they have, and how long it
/// takes.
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
    film.first_time = number(84, 6);
    film.last_time = number(90, 6);
    (film.given, film.pictures, film.sounds) = (0, 0, 0);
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
    let film = &c.kernel.film;
    film.room.saturating_sub(film.waiting())
}

/// Lets the program's own function read packets into the buffer.
pub fn put(c: &mut Console) -> u32 {
    let (buffer, wanted, free) = (c.a(0), c.a(1), c.a(2));
    let film = c.kernel.film;
    let count = wanted.min(free).min(room(c));
    // Up to the end of the buffer, where it begins again.
    let at = film.given % film.room.max(1);
    let count = count.min(film.room.saturating_sub(at));
    let [data, callback, argument] = [20, 24, 28].map(|at| c.read_word(buffer + at));
    if count == 0 || callback == 0 {
        return 0;
    }
    c.call_program(callback, [data + at * PACKET, count, argument], FILM);
    0
}

/// The function has read so many packets.
pub fn has_read(c: &mut Console, count: u32) {
    if count as i32 > 0 {
        let film = &mut c.kernel.film;
        film.given = film.given.saturating_add(count);
    }
}

/// Describes a piece of the film to the program.
fn write_piece(c: &mut Console, to: u32, time: u64) -> u32 {
    let time = c.kernel.film.first_time + time;
    for (i, value) in [(time >> 32) as u32, time as u32].into_iter().enumerate() {
        c.write_word(to + 4 * i as u32, value);
        c.write_word(to + 8 + 4 * i as u32, value);
    }
    c.write_word(to + 20, PACKET);
    0
}

fn is_there(film: &Film, time: u64) -> bool {
    film.first_time + time < film.last_time && film.needed(time) <= film.given
}

pub fn next_picture(c: &mut Console) -> u32 {
    let (to, film) = (c.a(2), c.kernel.film);
    let time = u64::from(film.pictures) * PICTURE_TIME;
    if !is_there(&film, time) {
        return NO_DATA;
    }
    c.kernel.film.pictures += 1;
    write_piece(c, to, time)
}

pub fn next_sound(c: &mut Console) -> u32 {
    let (to, film) = (c.a(2), c.kernel.film);
    let time = u64::from(film.sounds) * SOUND_TIME;
    if !is_there(&film, time) {
        return NO_DATA;
    }
    c.kernel.film.sounds += 1;
    write_piece(c, to, time)
}

pub fn decode_picture(c: &mut Console) -> u32 {
    let (wide, buffer, is_ready) = (c.a(2), c.a(3), c.a(4));
    let buffer = c.read_word(buffer);
    c.fill(buffer, wide.min(1024) * 272 * 4, 0);
    c.write_word(is_ready, 1);
    c.delay(5000 * MICROSECOND, 0)
}

pub fn end_pictures(c: &mut Console) -> u32 {
    c.write_word(c.a(3), 0);
    0
}

pub fn decode_sound(c: &mut Console) -> u32 {
    c.fill(c.a(2), 8192, 0);
    0
}

pub fn register_stream(c: &mut Console) -> u32 {
    c.kernel.new_uid()
}

pub fn picture_buffer(_: &mut Console) -> u32 {
    1
}

pub fn sound_sizes(c: &mut Console) -> u32 {
    let (size, output) = (c.a(1), c.a(2));
    c.write_word(size, 2112);
    c.write_word(output, 8192);
    0
}
