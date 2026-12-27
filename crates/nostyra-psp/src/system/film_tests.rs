//! Films, with calls as a program makes them.

use super::super::dialog_tests::call;
use super::*;
use crate::atrac3plus::pieces::PIECES;
use crate::h264::streams::{pictures, STREAMS};
use nostyra_core_kit::SavedState;

/// Where the program has the buffer, its packets, units, and the picture.
const BUFFER: u32 = 0x0894_0000;
pub const HANDLE: u32 = 0x0894_0100;
pub const PICTURE_UNIT: u32 = 0x0894_0200;
const SOUND_UNIT: u32 = 0x0894_0300;
pub const POINTER: u32 = 0x0894_0400;
const HEAD: u32 = 0x0894_0800;
const SOUND_BYTES: u32 = 0x0894_1000;
const PACKETS: u32 = 0x0895_0000;
const TO: u32 = 0x08A0_0000;
/// Packets in the program's buffer.
const ROOM: u32 = 14;

const FRAME: usize = 752;

fn stamp(mark: u8, time: u64) -> [u8; 5] {
    [
        mark << 4 | (time >> 30 << 1) as u8 | 1,
        (time >> 22) as u8,
        (time >> 15 << 1) as u8 | 1,
        (time >> 7) as u8,
        (time << 1) as u8 | 1,
    ]
}

/// Puts units of a stream into packets that are full but for the last. The number is that of
/// the pack which should come first.
fn packets(units: &[Vec<u8>], sound: bool, step: u64) -> Vec<(u64, Vec<u8>)> {
    let all = units.concat();
    let mut starts = Vec::new();
    units.iter().fold(0, |at, unit| {
        starts.push(at);
        at + unit.len()
    });
    let mut packets = Vec::new();
    let mut at = 0;
    while at < all.len() {
        let room = PACK - 14 - 6 - 3 - 10 - if sound { 4 } else { 0 };
        let end = all.len().min(at + room);
        let first = starts.iter().position(|start| (at..end).contains(start));
        let mut head = vec![0x81, 0, 0];
        // Times are not in every packet.
        if let Some(first) = first.filter(|first| sound || packets.len() % 3 == 0 || *first == 0) {
            let time = 90_000 + first as u64 * step;
            head = [
                &[0x81, 0xC0, 10][..],
                &stamp(3, time + 3003),
                &stamp(1, time),
            ]
            .concat();
        }
        if sound {
            head.extend([0; 4]);
        }
        let size = head.len() + end - at;
        let mut pack = vec![0, 0, 1, 0xBA, 0x44, 0, 4, 0, 4, 1, 1, 0x89, 0xC3, 0xF8];
        pack.extend([0, 0, 1, if sound { 0xBD } else { 0xE0 }]);
        pack.extend((size as u16).to_be_bytes());
        pack.extend(head);
        pack.extend(&all[at..end]);
        if let Some(left) = (PACK - pack.len()).checked_sub(6) {
            pack.extend([0, 0, 1, 0xBE]);
            pack.extend((left as u16).to_be_bytes());
        }
        pack.resize(PACK, 0xFF);
        let begun = starts.iter().filter(|&&start| start <= at).count() as u64;
        packets.push((begun * step, pack));
        at = end;
    }
    packets
}

fn sounds() -> Vec<Vec<u8>> {
    let sound = |i: usize| {
        let head = [0x0F, 0xD0, 0x28, 0x5C, 0, 0, 0, 0];
        let bytes = (0..FRAME - 8).map(|at| (at * 7 + i * 13) as u8 & 0x7F);
        head.into_iter().chain(bytes).collect()
    };
    (0..12).map(sound).collect()
}

/// A film with everything of a stream and some sound, without its head.
pub fn film(stream: &[u8]) -> Vec<Vec<u8>> {
    let units = pictures(stream);
    let units: Vec<Vec<u8>> = units.into_iter().map(<[u8]>::to_vec).collect();
    let mut all = packets(&units, false, 3003);
    all.extend(packets(&sounds(), true, 4180));
    all.sort_by_key(|packet| packet.0);
    all.into_iter().map(|packet| packet.1).collect()
}

pub fn open(c: &mut Console, packs: u32) {
    let head = [&b"PSMF0015\0\0\x08\0"[..], &(packs * PACKET).to_be_bytes()].concat();
    c.write_bytes(HEAD, &head);
    call(
        c,
        "sceMpegRingbufferConstruct",
        &[BUFFER, ROOM, PACKETS, ROOM * (104 + PACKET), 1, 0],
    );
    call(c, "sceMpegCreate", &[HANDLE, 0, 0x1_0000, BUFFER, 512, 0]);
    assert_eq!(
        call(c, "sceMpegQueryStreamOffset", &[HANDLE, HEAD, POINTER]),
        0
    );
    assert_eq!(c.read_word(POINTER), 2048);
    for (stream, unit) in [(0, PICTURE_UNIT), (1, SOUND_UNIT)] {
        assert_ne!(call(c, "sceMpegRegistStream", &[HANDLE, stream, 0]), 0);
        let place = match stream {
            0 => call(c, "sceMpegMallocAvcEsBuf", &[HANDLE]),
            _ => SOUND_BYTES,
        };
        call(c, "sceMpegInitAu", &[HANDLE, place, unit]);
    }
    c.write_word(POINTER, TO);
}

/// What the program's function for packets does.
pub fn feed(c: &mut Console, film: &[Vec<u8>], most: u32) {
    let free = call(c, "sceMpegRingbufferAvailableSize", &[BUFFER]);
    let given = c.kernel.film.given;
    let count = free.min(most).min(film.len() as u32 - given);
    for number in given..given + count {
        c.write_bytes(PACKETS + number % ROOM * PACKET, &film[number as usize]);
    }
    c.kernel.film.wanted = count;
    has_read(c, count);
}

fn sum(c: &mut Console) -> u64 {
    let picture = c.read_bytes(TO, 512 * 272 * 4).into_iter();
    picture.fold(0, |sum: u64, byte| {
        sum.wrapping_mul(0x100_0000_01B3).wrapping_add(byte.into())
    })
}

/// Plays a film to its end. Sums of the pictures, the times of everything, and the sound.
fn play(
    c: &mut Console,
    film: &[Vec<u8>],
    most: u32,
    mut between: impl FnMut(&mut Console),
) -> (Vec<u64>, Vec<u32>, Vec<u8>) {
    let (mut shown, mut times, mut sound) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..2 * film.len() + 60 {
        feed(c, film, most);
        between(c);
        if call(
            c,
            "sceMpegGetAvcAu",
            &[HANDLE, 1, PICTURE_UNIT, POINTER + 8],
        ) == 0
        {
            times.push(c.read_word(PICTURE_UNIT + 4));
            between(c);
            call(
                c,
                "sceMpegAvcDecode",
                &[HANDLE, PICTURE_UNIT, 512, POINTER, POINTER + 4],
            );
            if c.read_word(POINTER + 4) != 0 {
                shown.push(sum(c));
            }
        }
        if call(c, "sceMpegGetAtracAu", &[HANDLE, 2, SOUND_UNIT, 0]) == 0 {
            times.push(c.read_word(SOUND_UNIT + 4));
            let size = c.read_word(SOUND_UNIT + 20) as usize;
            sound.extend(c.read_bytes(SOUND_BYTES, size));
        }
    }
    call(
        c,
        "sceMpegAvcDecodeStop",
        &[HANDLE, 512, POINTER, POINTER + 4],
    );
    if c.read_word(POINTER + 4) != 0 {
        shown.push(sum(c));
    }
    (shown, times, sound)
}

#[test]
fn a_film_comes_out_as_it_went_in() {
    for (stream, count, _) in STREAMS {
        let film = film(stream);
        let mut c = super::super::idle_console();
        open(&mut c, film.len() as u32);
        let (shown, times, sound) = play(&mut c, &film, 5, |_| {});
        assert_eq!(shown.len(), count);
        assert_eq!(sound, sounds().concat());
        // Everything has the time that it was packed with.
        let mut expected: Vec<u32> = (0..count as u32).map(|i| 93_003 + 3003 * i).collect();
        expected.extend((0..12).map(|i| 93_003 + 4180 * i));
        let mut times = times;
        times.sort_unstable();
        expected.sort_unstable();
        assert_eq!(times, expected);

        // A state between any two calls changes nothing, and neither do packets that come one
        // by one.
        let mut other = super::super::idle_console();
        open(&mut other, film.len() as u32);
        let through_states = play(&mut other, &film, 1, |c| {
            let mut state = vec![0; c.state_size()];
            assert!(c.save_state(&mut state));
            c.kernel.film = Film::default();
            assert!(c.load_state(&state));
        });
        assert_eq!((through_states.0, through_states.2), (shown, sound));
    }
}

#[test]
fn damaged_films_end_too() {
    let film = film(STREAMS[0].0);
    let mut random = 1_u32;
    let mut random = move || {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        random
    };
    for round in 0..200 {
        let mut film = film.clone();
        for _ in 0..1 << (round % 8) {
            let pack = random() as usize % film.len();
            // Heads are worth the most.
            let at = random() as usize % if round % 2 == 0 { 40 } else { PACK };
            film[pack][at] = random() as u8;
        }
        film.truncate(1 + random() as usize % 12);
        let mut c = super::super::idle_console();
        open(&mut c, film.len() as u32 + random() % 2);
        play(&mut c, &film, 5, |_| {});
        // The buffer is not blocked by what is wrong.
        c.kernel.film.packets = 0;
        play(&mut c, &film, 5, |_| {});
        assert_eq!(
            call(&mut c, "sceMpegGetAvcAu", &[HANDLE, 1, PICTURE_UNIT, 0]),
            NO_DATA
        );
    }
}

/// Bits of a set of parameters.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.0.extend((0..count).rev().map(|i| value >> i & 1 != 0));
    }

    fn short(&mut self, value: u32) {
        let size = (value + 1).ilog2();
        self.put(0, size);
        self.put(value + 1, size + 1);
    }

    fn bytes(&self) -> Vec<u8> {
        let byte = |bits: &[bool]| {
            (0..8).fold(0, |all, i| all << 1 | u8::from(bits.get(i) == Some(&true)))
        };
        self.0.chunks(8).map(byte).collect()
    }
}

/// Another sequence after a slice must not change the picture that it belongs to.
#[test]
fn a_picture_keeps_its_size() {
    let parts = pictures(STREAMS[0].0);
    for (wide, high) in [(30, 17), (1, 1), (17, 17), (2, 17)] {
        for order in [0, 2] {
            let mut bits = Bits::default();
            bits.put(77, 8);
            bits.put(30, 16);
            for number in [0, 0, order] {
                bits.short(number);
            }
            if order == 0 {
                bits.short(2);
            }
            bits.short(2);
            bits.put(0, 1);
            bits.short(wide - 1);
            bits.short(high - 1);
            bits.put(0b11001, 5);
            let other = [&[0, 0, 1, 0x67][..], &bits.bytes()].concat();
            for place in 0..3 {
                let mut c = super::super::idle_console();
                open(&mut c, 1);
                for (i, part) in parts.iter().enumerate() {
                    c.kernel.film.pictures[0] = match place {
                        _ if i != 1 => part.to_vec(),
                        0 => [part, &other[..]].concat(),
                        1 => [part, &other[..], part].concat(),
                        _ => [&other[..], part].concat(),
                    };
                    let arguments = [HANDLE, PICTURE_UNIT, 512, POINTER, POINTER + 4];
                    call(&mut c, "sceMpegAvcDecode", &arguments);
                }
            }
        }
    }
}

/// Plays a film for a program that reads packs only when there is room for so many. Gives the
/// numbers of pictures and pieces of sound.
fn play_in_chunks(film: &[Vec<u8>], chunk: u32) -> [usize; 2] {
    let mut c = super::super::idle_console();
    open(&mut c, film.len() as u32);
    let mut found = [0; 2];
    for _ in 0..4 * film.len() + 100 {
        let left = film.len() as u32 - c.kernel.film.given;
        if call(&mut c, "sceMpegRingbufferAvailableSize", &[BUFFER]) >= chunk.min(left) {
            feed(&mut c, film, chunk);
        }
        let picture = call(&mut c, "sceMpegGetAvcAu", &[HANDLE, 1, PICTURE_UNIT, 0]);
        let sound = call(&mut c, "sceMpegGetAtracAu", &[HANDLE, 2, SOUND_UNIT, 0]);
        found[0] += usize::from(picture == 0);
        found[1] += usize::from(sound == 0);
    }
    found
}

#[test]
fn a_stream_that_is_not_there_does_not_hold_the_film_up() {
    let units: Vec<Vec<u8>> = (0..8)
        .flat_map(|_| pictures(STREAMS[2].0))
        .map(<[u8]>::to_vec)
        .collect();
    let many: Vec<Vec<u8>> = (0..20).flat_map(|_| sounds()).collect();
    let packs = |units: &[Vec<u8>], sound| -> Vec<Vec<u8>> {
        let packets = packets(units, sound, 3003).into_iter();
        packets.map(|packet| packet.1).collect()
    };
    let (shown, heard) = (packs(&units, false), packs(&sounds(), true));
    let long = [packs(&units[..3], false), packs(&many, true)].concat();
    for (film, count) in [
        (&shown, [units.len(), 0]),
        (&[heard, shown.clone()].concat(), [units.len(), 12]),
        (&long, [3, many.len()]),
    ] {
        for chunk in [1, 5, 7, 8] {
            assert_eq!(play_in_chunks(film, chunk), count, "{chunk}");
        }
    }
}

#[test]
fn a_stream_can_begin_in_the_middle() {
    let many: Vec<Vec<u8>> = (0..10).flat_map(|_| sounds()).collect();
    let packets = packets(&many, true, 4180).into_iter();
    let film: Vec<Vec<u8>> = packets.map(|packet| packet.1).collect();
    let mut c = super::super::idle_console();
    open(&mut c, film.len() as u32);
    let [pictures, sound] = [0, 1].map(|i| c.kernel.film.streams[i].uid);
    call(&mut c, "sceMpegUnRegistStream", &[HANDLE, pictures]);
    let mut times = Vec::new();
    for i in 0..400 {
        feed(&mut c, &film, ROOM);
        if i == 60 {
            call(&mut c, "sceMpegUnRegistStream", &[HANDLE, sound]);
            call(&mut c, "sceMpegRegistStream", &[HANDLE, 1, 0]);
            let film = &c.kernel.film;
            assert!(film.streams[1].reader.pack >= film.given - ROOM);
        }
        if call(&mut c, "sceMpegGetAtracAu", &[HANDLE, 1, SOUND_UNIT, 0]) == 0 {
            times.push(c.read_word(SOUND_UNIT + 4));
        }
    }
    // Nothing from before comes again but what is still in the buffer.
    let again = times.windows(2).filter(|times| times[0] >= times[1]);
    assert!(again.count() <= 1);
    let expected = 93_003 + 4180 * (many.len() as u32 - 1);
    assert_eq!(times.last(), Some(&expected));
}

#[test]
fn each_film_has_both_places_for_pictures() {
    let mut c = super::super::idle_console();
    open(&mut c, 1);
    for end in ["sceMpegDelete", "sceMpegFinish"] {
        call(
            &mut c,
            "sceMpegCreate",
            &[HANDLE, 0, 0x1_0000, BUFFER, 512, 0],
        );
        for place in [1, 2, 0] {
            assert_eq!(call(&mut c, "sceMpegMallocAvcEsBuf", &[HANDLE]), place);
        }
        call(&mut c, end, &[HANDLE]);
    }
}

/// Numbers from a damaged state must not make a call endless.
#[test]
fn a_state_cannot_have_more_packs_than_the_buffer() {
    let mut c = super::super::idle_console();
    open(&mut c, 1);
    let film = &mut c.kernel.film;
    (film.given, film.packets) = (u32::MAX - 1, u32::MAX);
    film.streams[1].reader.pack = 5;
    let mut state = vec![0; c.state_size()];
    assert!(c.save_state(&mut state));
    assert!(c.load_state(&state));
    assert_eq!(c.kernel.film.streams[1].reader.pack, u32::MAX - 1 - ROOM);
    for name in ["sceMpegGetAtracAu", "sceMpegGetAvcAu"] {
        assert_eq!(call(&mut c, name, &[HANDLE, 1, SOUND_UNIT, 0]), NO_DATA);
    }
}

#[test]
fn a_film_says_which_levels_its_colours_have() {
    assert_eq!(pictures::colour([16, 128, 128], false), [0; 3]);
    assert_eq!(pictures::colour([235, 128, 128], false), [255; 3]);
    assert_eq!(pictures::colour([16, 128, 128], true), [16; 3]);
    assert_eq!(pictures::colour([255, 128, 128], true), [255; 3]);
    assert_eq!(pictures::colour([81, 90, 240], false), [254, 0, 0]);
}

#[test]
fn sound_is_decoded() {
    let mut c = super::super::idle_console();
    for piece in PIECES {
        let sides = if piece.is_single { 0x24 } else { 0x28 };
        let size = piece.size / 8 - 1;
        let head = [0x0F, 0xD0, sides | (size >> 8) as u8, size as u8];
        call(&mut c, "sceMpegFlushAllStream", &[HANDLE]);
        c.write_word(SOUND_UNIT + 16, SOUND_BYTES);
        c.write_word(SOUND_UNIT + 20, 8 + piece.size as u32);
        let mut decode = |head: [u8; 4], block: &[u8]| {
            c.write_bytes(SOUND_BYTES, &[&head[..], &[0; 4], block].concat());
            let arguments = [HANDLE, SOUND_UNIT, TO, 1];
            assert_eq!(call(&mut c, "sceMpegAtracDecode", &arguments), 0);
            c.read_bytes(TO, SOUND_OUTPUT as usize)
        };
        let heard: Vec<u8> = piece.blocks().flat_map(|it| decode(head, it)).collect();
        let samples = piece.decode().0.into_iter().flatten();
        assert!(heard.into_iter().eq(samples.flat_map(i16::to_le_bytes)));
        // What is something else is silent after the end of the last piece.
        let ends = [0; 2].map(|_| decode([0; 4], piece.file));
        assert_eq!(ends[1][1000..], [0; 7192]);
    }
}

/// A program that turns pictures into colours itself gets the same ones. What is not a picture
/// is refused, as by PPSSPP.
#[test]
fn levels_become_the_same_colours() {
    const LEVELS: u32 = 0x08B0_0000;
    const COLOURS: u32 = 0x08C0_0000;
    const PART: u32 = 0x0894_0500;
    const DONE: u32 = POINTER + 4;
    let parts = pictures(STREAMS[0].0);
    let mut c = super::super::idle_console();
    open(&mut c, 1);
    for (kind, wide, high, size) in [
        (1, 480, 272, 0x2_FD80),
        (2, 480, 272, 0x80),
        (1, 16, 16, 0x200),
    ] {
        let to = &[HANDLE, kind, wide, high, DONE];
        assert_eq!(call(&mut c, "sceMpegAvcQueryYCbCrSize", to), 0);
        assert_eq!(c.read_word(DONE), size);
    }
    for (kind, wide, high) in [
        (0, 480, 272),
        (3, 480, 272),
        (1, 500, 272),
        (1, 0, 0),
        (1, 8, 8),
    ] {
        for name in ["sceMpegAvcQueryYCbCrSize", "sceMpegAvcInitYCbCr"] {
            let to = &[HANDLE, kind, wide, high, LEVELS];
            assert_eq!(call(&mut c, name, to), NOT_A_FILM);
        }
    }

    let mut decoder = Decoder::default();
    decoder.decode(parts[0]);
    decoder.end();
    let [wide, high] = decoder.picture().size.map(|blocks| 16 * blocks as u32);
    let init = &[HANDLE, 1, wide, high, LEVELS];
    assert_eq!(call(&mut c, "sceMpegAvcInitYCbCr", init), 0);
    // The same pictures, once as colours and once as levels.
    let mut plain = super::super::idle_console();
    open(&mut plain, 1);
    c.write_word(POINTER, LEVELS);
    let mut shown = 0;
    for part in &parts {
        for c in [&mut plain, &mut c] {
            c.kernel.film.pictures[0] = part.to_vec();
        }
        let to = &[HANDLE, PICTURE_UNIT, 512, POINTER, DONE];
        call(&mut plain, "sceMpegAvcDecode", to);
        let to = &[HANDLE, PICTURE_UNIT, POINTER, DONE];
        call(&mut c, "sceMpegAvcDecodeYCbCr", to);
        assert_eq!(c.read_word(DONE), plain.read_word(DONE));
        if c.read_word(DONE) == 0 {
            continue;
        }
        shown += 1;
        for [x, y, columns, rows] in [[0, 0, 480, 272], [16, 0, 16, 16], [0, 16, 512, 288]] {
            c.write_bytes(COLOURS, &[0xEE; 512 * 272 * 4]);
            for (i, value) in [x, y, columns, rows].into_iter().enumerate() {
                c.write_word(PART + 4 * i as u32, value);
            }
            let to = &[HANDLE, LEVELS, PART, 512, COLOURS];
            assert_eq!(call(&mut c, "sceMpegAvcCsc", to), 0);
            for (row, column) in (0..272).flat_map(|row| (0..512).map(move |x| (row, x))) {
                let is_in = column < columns.min(wide.saturating_sub(x))
                    && row < rows.min(high.saturating_sub(y));
                let expected = match is_in {
                    true => plain.read_word(TO + 4 * (512 * (row + y) + column + x)),
                    false => 0xEEEE_EEEE,
                };
                let found = c.read_word(COLOURS + 4 * (512 * row + column));
                assert_eq!(found, expected, "{row} {column}");
            }
        }
    }
    assert_ne!(shown, 0);
    for (at, value) in [(0, 8), (4, -16_i32 as u32), (12, 20)] {
        c.write_bytes(PART, &[0; 16]);
        c.write_word(PART + at, value);
        let to = &[HANDLE, LEVELS, PART, 512, COLOURS];
        assert_eq!(call(&mut c, "sceMpegAvcCsc", to), NOT_A_FILM);
    }
    // A head that a program has made up.
    c.write_bytes(PART, &[0; 16]);
    for size in [0, 18, 0x1000_0011, u32::MAX] {
        c.write_word(LEVELS, size);
        let to = &[HANDLE, LEVELS, PART, 512, COLOURS];
        assert_eq!(call(&mut c, "sceMpegAvcCsc", to), NOT_A_FILM);
    }
}
