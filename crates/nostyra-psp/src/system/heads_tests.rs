//! Heads of films. All numbers are what PPSSPP gives to a program of our own.

use super::super::dialog_tests::call;
use super::*;

const FILM: u32 = 0x0890_0000;
const AT: u32 = 0x0890_1000;
const TO: u32 = 0x0890_2000;

fn write_head(c: &mut Console, version: &[u8; 4], streams: &[(u8, u8)]) {
    let mut head = b"PSMF".to_vec();
    head.extend(version);
    head.resize(STREAMS as usize, 0);
    head.extend((streams.len() as u16).to_be_bytes());
    for &(id, own) in streams {
        let blocks = if id == 0xBD { [0; 2] } else { [30, 17] };
        head.extend([id, own, 0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        head.extend(blocks);
        head.extend([0, 0]);
    }
    c.write_bytes(AT, &head);
}

#[test]
fn heads_tell_about_their_streams() {
    let mut c = super::super::idle_console();
    let ids = [
        (0xE0, 0),
        (0xE1, 0),
        (0xBD, 0),
        (0xBD, 1),
        (0xBD, 0x10),
        (0xBD, 0x11),
        (0xBD, 0x20),
    ];
    write_head(&mut c, b"0014", &ids);
    assert_eq!(call(&mut c, "scePsmfSetPsmf", &[FILM, AT]), 0);
    assert_eq!(call(&mut c, "scePsmfGetPsmfVersion", &[FILM]), 14);
    assert_eq!(call(&mut c, "scePsmfGetNumberOfStreams", &[FILM]), 7);
    for (kind, count) in [(0, 2), (1, 2), (2, 2), (3, 1), (15, 4), (16, 0)] {
        let found = call(&mut c, "scePsmfGetNumberOfSpecificStreams", &[FILM, kind]);
        assert_eq!(found, count, "{kind}");
    }
    let kinds = [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1), (3, 0)];
    for (index, (kind, number)) in kinds.into_iter().enumerate() {
        assert_eq!(
            call(&mut c, "scePsmfSpecifyStream", &[FILM, index as u32]),
            0
        );
        let result = call(&mut c, "scePsmfGetCurrentStreamType", &[FILM, TO, TO + 4]);
        assert_eq!(result, 0);
        assert_eq!([c.read_word(TO), c.read_word(TO + 4)], [kind, number]);
        let result = call(&mut c, "scePsmfGetVideoInfo", &[FILM, TO]);
        if kind == 0 {
            assert_eq!(result, 0);
            assert_eq!([c.read_word(TO), c.read_word(TO + 4)], [480, 272]);
        } else {
            assert_eq!(result, NOT_THERE);
        }
    }
    assert_eq!(call(&mut c, "scePsmfSpecifyStream", &[FILM, 7]), NOT_THERE);
    let result = call(&mut c, "scePsmfGetVideoInfo", &[FILM, TO]);
    assert_eq!(result, NO_FILM);
}

#[test]
fn what_is_no_film_is_refused() {
    let mut c = super::super::idle_console();
    assert_eq!(call(&mut c, "scePsmfGetNumberOfStreams", &[FILM]), NO_FILM);
    for (version, result) in [
        (b"0012", 0),
        (b"0015", 0),
        (b"0016", NOT_KNOWN),
        (b"\xFF012", NOT_A_FILM),
    ] {
        write_head(&mut c, version, &[(0xE0, 0)]);
        assert_eq!(call(&mut c, "scePsmfSetPsmf", &[FILM, AT]), result);
        let version = call(&mut c, "scePsmfGetPsmfVersion", &[FILM]);
        assert_eq!(version == NO_FILM, result != 0);
    }
    assert_eq!(call(&mut c, "scePsmfSetPsmf", &[FILM, 0]), NOT_A_FILM);
    assert_eq!(call(&mut c, "scePsmfSetPsmf", &[0, AT]), NOT_KNOWN);
    assert_eq!(call(&mut c, "scePsmfGetPsmfVersion", &[0]), NO_FILM);
}
