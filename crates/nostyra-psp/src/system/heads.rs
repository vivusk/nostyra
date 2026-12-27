//! What the head of a film says about it: the functions of `scePsmf`. Programs have a structure
//! of their own for it, of which only the library knows what is in it. Heads of films, and
//! heads with other streams made from them, were given to this library in PPSSPP.

use crate::console::Console;

const NO_FILM: u32 = 0x8061_5001;
const NOT_KNOWN: u32 = 0x8061_5002;
const NOT_THERE: u32 = 0x8061_5100;
const NOT_A_FILM: u32 = 0x8061_5501;

/// Where the structure has the number of the chosen stream, and the address of the head.
const CHOSEN: u32 = 24;
const HEAD: u32 = 28;

/// Where a head has the number of its streams, and what it says about each.
const STREAMS: u32 = 0x80;
const STREAM: u32 = 16;
/// More have no numbers: 16 of each kind.
const MOST_STREAMS: u32 = 64;

/// Kinds of streams.
const PICTURES: u32 = 0;
const PLAIN_SOUND: u32 = 2;
const DATA: u32 = 3;
/// Stands for all kinds of sound.
const ANY_SOUND: u32 = 15;

/// The oldest and the newest version there is.
const VERSIONS: std::ops::RangeInclusive<u32> = 12..=15;

fn version(c: &mut Console, head: u32) -> Option<u32> {
    let bytes = c.read_bytes(head, 8);
    let digits = bytes.strip_prefix(b"PSMF")?;
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// The head of the film that a structure is about.
fn head(c: &mut Console) -> Result<u32, u32> {
    let film = c.a(0);
    let head = c.read_word(film.wrapping_add(HEAD));
    match version(c, head) {
        Some(version) if film != 0 && VERSIONS.contains(&version) => Ok(head),
        _ => Err(NO_FILM),
    }
}

fn count(c: &mut Console, head: u32) -> u32 {
    let bytes = c.read_bytes(head.wrapping_add(STREAMS), 2);
    let count = bytes
        .iter()
        .fold(0, |all, &byte| all << 8 | u32::from(byte));
    count.min(MOST_STREAMS)
}

/// Kind and number of a stream, and the size of its pictures in blocks of 16.
fn stream(c: &mut Console, head: u32, index: u32) -> (u32, u32, [u8; 2]) {
    let at = head.wrapping_add(STREAMS + 2 + STREAM * index);
    let bytes = c.read_bytes(at, STREAM as usize);
    let (id, own) = (u32::from(bytes[0]), u32::from(bytes[1]));
    let (kind, number) = match id {
        // Sound has a second number inside of its packets.
        0xBD => (1 + (own >> 4), own & 15),
        _ => (PICTURES, id & 15),
    };
    (kind, number, [bytes[12], bytes[13]])
}

fn chosen(c: &mut Console) -> Result<(u32, u32, [u8; 2]), u32> {
    let head = head(c)?;
    let index = c.read_word(c.a(0).wrapping_add(CHOSEN));
    if index >= count(c, head) {
        return Err(NO_FILM);
    }
    Ok(stream(c, head, index))
}

fn answer(result: Result<u32, u32>) -> u32 {
    result.unwrap_or_else(|error| error)
}

pub fn open(c: &mut Console) -> u32 {
    let (film, head) = (c.a(0), c.a(1));
    if film == 0 {
        return NOT_KNOWN;
    }
    c.write_word(film.wrapping_add(CHOSEN), 0);
    c.write_word(film.wrapping_add(HEAD), head);
    match version(c, head) {
        Some(version) if VERSIONS.contains(&version) => 0,
        Some(_) => NOT_KNOWN,
        None => NOT_A_FILM,
    }
}

pub fn version_of(c: &mut Console) -> u32 {
    let head = head(c);
    answer(head.and_then(|head| version(c, head).ok_or(NO_FILM)))
}

pub fn streams(c: &mut Console) -> u32 {
    let head = head(c);
    answer(head.map(|head| count(c, head)))
}

/// How many streams of a kind there are.
pub fn streams_of(c: &mut Console) -> u32 {
    let wanted = c.a(1);
    let head = match head(c) {
        Ok(head) => head,
        Err(error) => return error,
    };
    let fits = |kind| match wanted {
        ANY_SOUND => (PICTURES + 1..=PLAIN_SOUND).contains(&kind),
        _ => kind == wanted && kind <= DATA,
    };
    let all = 0..count(c, head);
    all.filter(|&index| fits(stream(c, head, index).0)).count() as u32
}

/// Chooses the stream that the other functions tell about. After one that is not there, none is
/// chosen.
pub fn choose(c: &mut Console) -> u32 {
    let (film, index) = (c.a(0), c.a(1));
    let head = match head(c) {
        Ok(head) => head,
        Err(error) => return error,
    };
    let is_there = index < count(c, head);
    let index = if is_there { index } else { u32::MAX };
    c.write_word(film.wrapping_add(CHOSEN), index);
    if is_there {
        0
    } else {
        NOT_THERE
    }
}

pub fn kind(c: &mut Console) -> u32 {
    let (to_kind, to_number) = (c.a(1), c.a(2));
    let chosen = chosen(c);
    answer(chosen.map(|(kind, number, _)| {
        c.write_word(to_kind, kind);
        c.write_word(to_number, number);
        0
    }))
}

/// Width and height of the pictures.
pub fn picture_size(c: &mut Console) -> u32 {
    let to = c.a(1);
    let chosen = chosen(c);
    answer(chosen.and_then(|(kind, _, blocks)| {
        if kind != PICTURES {
            return Err(NOT_THERE);
        }
        let [wide, high] = blocks.map(|blocks| 16 * u32::from(blocks));
        c.write_word(to, wide);
        c.write_word(to.wrapping_add(4), high);
        Ok(0)
    }))
}

#[cfg(test)]
#[path = "heads_tests.rs"]
mod tests;
