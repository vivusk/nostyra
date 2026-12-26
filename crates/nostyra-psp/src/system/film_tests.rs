//! Films, with calls as a program makes them.

use super::super::dialog_tests::call;
use super::*;
use crate::h264::streams::{pictures, STREAMS};
use nostyra_core_kit::SavedState;

/// Where the program has the buffer, its packets, units, and the picture.
const BUFFER: u32 = 0x0890_0000;
const HANDLE: u32 = 0x0890_0100;
const PICTURE_UNIT: u32 = 0x0890_0200;
const SOUND_UNIT: u32 = 0x0890_0300;
const POINTER: u32 = 0x0890_0400;
const HEAD: u32 = 0x0890_0800;
const SOUND_BYTES: u32 = 0x0890_1000;
const PACKETS: u32 = 0x0891_0000;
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
fn film(stream: &[u8]) -> Vec<Vec<u8>> {
    let units = pictures(stream);
    let units: Vec<Vec<u8>> = units.into_iter().map(<[u8]>::to_vec).collect();
    let mut all = packets(&units, false, 3003);
    all.extend(packets(&sounds(), true, 4180));
    all.sort_by_key(|packet| packet.0);
    all.into_iter().map(|packet| packet.1).collect()
}

fn open(c: &mut Console, packs: u32) {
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
fn feed(c: &mut Console, film: &[Vec<u8>], most: u32) {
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
