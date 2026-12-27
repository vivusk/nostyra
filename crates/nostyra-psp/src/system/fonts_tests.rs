//! What programs get from the library for fonts. The numbers of fonts are those that PPSSPP
//! gives for the same calls.

use crate::cpu::reg;
use crate::system::desk::{Desk, DATA};

const ERROR: u32 = DATA + 0x100;
const WISH: u32 = DATA + 0x200;
const TO: u32 = DATA + 0x1000;
const CANVAS: u32 = DATA + 0x2000;
const DOTS: u32 = DATA + 0x3000;

fn desk() -> (Desk, u32) {
    let mut desk = Desk::new();
    let uid = desk.thread(0x20);
    desk.become_thread(uid);
    desk.console.write_word(DATA + 4, 18);
    let library = desk.call("sceFontNewLib", &[DATA, ERROR]);
    assert_eq!(desk.console.read_word(ERROR), 0);
    (desk, library)
}

fn open(desk: &mut Desk, library: u32, number: u32) -> u32 {
    let font = desk.call("sceFontOpen", &[library, number, 0, ERROR]);
    assert_ne!(font, 0);
    font
}

#[test]
fn searches_end_where_they_do_in_ppsspp() {
    // Size, family, style, language, country, names; exactly this one, and the nearest one.
    type Case = (f32, [u16; 4], &'static str, &'static str, i32, u32);
    let cases: [Case; 18] = [
        (0.0, [0, 0, 0, 0], "", "", 0, 0),
        (0.0, [0, 0, 1, 0], "", "", 0, 0),
        (0.0, [0, 0, 2, 0], "", "", 1, 16),
        (0.0, [2, 0, 0, 0], "", "", 2, 16),
        (0.0, [1, 1, 0, 0], "", "", 1, 17),
        (0.0, [1, 5, 0, 0], "", "", 5, 13),
        (0.0, [0, 2, 2, 0], "", "", 3, 12),
        (7.0, [0, 0, 0, 0], "", "", 9, 9),
        (7.0, [0, 0, 2, 0], "", "", 9, 9),
        (12.0, [0, 0, 2, 0], "", "", -1, 1),
        (8.5, [1, 0, 2, 0], "", "", -1, 9),
        (0.0, [0, 0, 0, 0], "", "ltn8.pgf", 9, 9),
        (0.0, [0, 0, 0, 0], "FTT-NewRodin Pro Latin", "", 1, 15),
        (0.0, [0, 0, 0, 0], "nothing", "", -1, 0),
        (0.0, [0, 0, 4, 0], "", "", -1, 0),
        (0.0, [0, 0, 0, 3], "", "", 17, 17),
        (10.125, [1, 6, 2, 1], "", "", 7, 7),
        (0.0, [3, 0, 2, 0], "", "", -1, 16),
    ];
    let (mut desk, library) = desk();
    for (size, [family, style, language, country], name, file, exact, nearest) in cases {
        let c = &mut desk.console;
        c.fill(WISH, 168, 0);
        c.write_word(WISH, size.to_bits());
        c.write_word(WISH + 4, size.to_bits());
        for (i, value) in [family, style, 0, language, 0, country].iter().enumerate() {
            c.write_bytes(WISH + 20 + 2 * i as u32, &value.to_le_bytes());
        }
        c.write_bytes(WISH + 32, name.as_bytes());
        c.write_bytes(WISH + 96, file.as_bytes());
        let arguments = [library, WISH, ERROR];
        let found = desk.call("sceFontFindFont", &arguments) as i32;
        let near = desk.call("sceFontFindOptimumFont", &arguments);
        assert_eq!(
            (found, near),
            (exact, nearest),
            "{size} {family} {style} {name}{file}"
        );
    }
}

#[test]
fn each_letter_fits_into_what_the_font_says() {
    let (mut desk, library) = desk();
    for number in 0..18 {
        let font = open(&mut desk, library, number);
        assert_eq!(desk.call("sceFontGetFontInfo", &[font, TO]), 0);
        let c = &mut desk.console;
        let most = [c.read_word(TO + 80) & 0xFFFF, c.read_word(TO + 80) >> 16];
        assert!(most[0] < 32 && most[1] < 28, "{number}: {most:?}");
        for code in 0x20..0x180 {
            let arguments = [font, code, TO];
            assert_eq!(desk.call("sceFontGetCharInfo", &arguments), 0);
            let size = [0, 4].map(|i| desk.console.read_word(TO + i));
            assert!(size[0] <= most[0] && size[1] <= most[1]);
            desk.call("sceFontGetCharImageRect", &arguments);
            assert_eq!(desk.console.read_word(TO), size[0] | size[1] << 16);
        }
        desk.call("sceFontClose", &[font]);
        let closed = desk.call("sceFontGetCharInfo", &[font, 0x41, TO]);
        assert_eq!(closed, super::BAD_ARGUMENT);
    }
}

#[test]
fn the_largest_japanese_letter_is_known() {
    let look = super::STYLES[0].look();
    assert_eq!(super::largest(look), super::LARGEST_JAPANESE);
}

#[test]
fn only_the_first_font_has_japanese_letters() {
    let (mut desk, library) = desk();
    let mut size = |number, code| {
        let font = open(&mut desk, library, number);
        assert_eq!(desk.call("sceFontGetCharInfo", &[font, code, TO]), 0);
        desk.call("sceFontClose", &[font]);
        [0, 4, 48].map(|i| desk.console.read_word(TO + i))
    };
    for code in ['あ', '永', '龍'].map(u32::from) {
        let [wide, high, advance] = size(0, code);
        assert!((14..=19).contains(&wide) && (14..=20).contains(&high));
        assert_eq!(advance, 1152);
        assert_eq!(size(1, code), size(1, super::INSTEAD));
    }
    // Korean ones are nowhere.
    assert_eq!(size(0, 0xAC00), size(0, super::INSTEAD));
    assert_eq!(size(0, 0x41), size(1, 0x41));
}

/// Draws a letter and gives the bytes.
fn drawn(desk: &mut Desk, font: u32, canvas: [i32; 6], name: &str, part: [u32; 4]) -> Vec<u8> {
    let [format, x, y, wide, high, row_size] = canvas;
    let c = &mut desk.console;
    let words = [format, x, y, wide | high << 16, row_size, DOTS as i32];
    for (i, word) in words.into_iter().enumerate() {
        c.write_word(CANVAS + 4 * i as u32, word as u32);
    }
    let size = (row_size * high) as u32;
    c.fill(DOTS, size + 64, 0x31);
    let [a, b, d, e] = part;
    let arguments = [font, u32::from(b'g'), CANVAS, a, b, d, e];
    assert_eq!(desk.call(name, &arguments), 0);
    let c = &mut desk.console;
    assert_eq!(
        c.read_bytes(DOTS + size, 64),
        [0x31; 64],
        "beyond the canvas"
    );
    c.read_bytes(DOTS, size as usize)
}

#[test]
fn all_formats_show_the_same_letter() {
    let (mut desk, library) = desk();
    let font = open(&mut desk, library, 1);
    let name = "sceFontGetCharGlyphImage";
    let bytes = drawn(&mut desk, font, [2, 0, 0, 24, 20, 24], name, [0; 4]);
    assert!(bytes.contains(&255));
    assert!(bytes.iter().all(|&byte| byte >= 0x31));
    // Half bytes: what is there already is 1 in one half and 3 in the other.
    for format in [0, 1] {
        let halves = drawn(&mut desk, font, [format, 0, 0, 24, 20, 12], name, [0; 4]);
        for (i, &whole) in bytes.iter().enumerate() {
            let is_upper = i % 2 != format as usize;
            let (half, before) = if is_upper {
                (halves[i / 2] >> 4, 3)
            } else {
                (halves[i / 2] & 15, 1)
            };
            let dot = (whole - 0x31).div_ceil(17);
            if whole < 255 {
                assert_eq!(half, (dot + before).min(15), "{format} {i}");
            }
        }
    }
    for (format, count) in [(3, 3), (4, 4)] {
        let canvas = [format, 0, 0, 24, 20, 24 * count];
        let wide = drawn(&mut desk, font, canvas, name, [0; 4]);
        let expected: Vec<u8> = bytes
            .iter()
            .flat_map(|&byte| std::iter::repeat_n(byte, count as usize))
            .collect();
        assert_eq!(wide, expected);
    }
}

#[test]
fn letters_stay_on_the_canvas() {
    let (mut desk, library) = desk();
    let font = open(&mut desk, library, 1);
    let name = "sceFontGetCharGlyphImage";
    let whole = drawn(&mut desk, font, [2, 0, 0, 24, 20, 24], name, [0; 4]);
    let clip = "sceFontGetCharGlyphImage_Clip";
    let part = drawn(&mut desk, font, [2, 0, 0, 24, 20, 24], clip, [2, 3, 5, 6]);
    for (i, (&part, &whole)) in part.iter().zip(&whole).enumerate() {
        let is_inside = (2..7).contains(&(i % 24)) && (3..9).contains(&(i / 24));
        assert_eq!(part, if is_inside { whole } else { 0x31 });
    }
    // Five dots further to the right, and three up.
    let moved = drawn(
        &mut desk,
        font,
        [2, 5 * 64, -3 * 64, 24, 20, 24],
        name,
        [0; 4],
    );
    assert_eq!(moved[24 + 5..24 + 17], whole[4 * 24..4 * 24 + 12]);
    for at in [i32::MIN, -700, 1400, i32::MAX] {
        for (x, y) in [(at, 0), (0, at), (at, at)] {
            for shadow in ["Char", "Shadow"] {
                let name = format!("sceFontGet{shadow}GlyphImage");
                drawn(&mut desk, font, [2, x, y, 24, 20, 24], &name, [0; 4]);
                let all = [u32::MAX; 4];
                let name = format!("{name}_Clip");
                drawn(&mut desk, font, [0, x, y, 24, 20, 12], &name, all);
            }
        }
    }
}

#[test]
fn missing_letters_have_a_replacement() {
    let (mut desk, library) = desk();
    let font = open(&mut desk, library, 1);
    let size = |desk: &mut Desk, code| {
        desk.call("sceFontGetCharImageRect", &[font, code, TO]);
        desk.console.read_word(TO)
    };
    assert_eq!(size(&mut desk, 0x3042), size(&mut desk, b'_'.into()));
    desk.call("sceFontSetAltCharacterCode", &[library, b'?'.into()]);
    assert_eq!(size(&mut desk, 0x3042), size(&mut desk, b'?'.into()));
    assert_eq!(size(&mut desk, 0), 0);
}

#[test]
fn a_font_ends_with_its_library() {
    let (mut desk, library) = desk();
    let font = open(&mut desk, library, 0);
    assert_eq!(desk.call("sceFontGetNumFontList", &[library, ERROR]), 18);
    assert_eq!(desk.call("sceFontOpen", &[library, 18, 0, ERROR]), 0);
    assert_eq!(desk.console.read_word(ERROR), super::BAD_ARGUMENT);
    desk.call("sceFontDoneLib", &[library]);
    let gone = desk.call("sceFontGetFontInfo", &[font, TO]);
    assert_eq!(gone, super::BAD_ARGUMENT);
    assert_eq!(desk.call("sceFontOpen", &[library, 0, 0, ERROR]), 0);
    assert_eq!(desk.console.read_word(ERROR), super::BAD_LIBRARY);
}

#[test]
fn points_are_not_dots() {
    let (mut desk, library) = desk();
    for (name, value, expected) in [
        ("sceFontPointToPixelH", 9.0_f32, 16.0_f32),
        ("sceFontPixelToPointV", 32.0, 18.0),
        ("sceFontPointToPixelV", f32::NAN, f32::INFINITY),
    ] {
        desk.console.cpu.f[12] = value.to_bits();
        desk.call(name, &[library, ERROR]);
        assert_eq!(desk.console.cpu.f[0], expected.to_bits(), "{name}");
    }
    desk.console.cpu.r[reg::V0] = 0;
}

/// Real handles, and otherwise anything. With overflow checks this looks for sums that are too
/// large, too.
#[test]
fn noise_does_no_harm() {
    let (mut desk, library) = desk();
    let font = open(&mut desk, library, 3);
    let mut random = 0x1234_5678_u32;
    let mut next = || {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        random
    };
    let names = [
        "sceFontFindFont",
        "sceFontFindOptimumFont",
        "sceFontGetFontInfo",
        "sceFontGetFontList",
        "sceFontGetFontInfoByIndexNumber",
        "sceFontGetCharInfo",
        "sceFontGetShadowInfo",
        "sceFontGetCharGlyphImage",
        "sceFontGetCharGlyphImage_Clip",
        "sceFontGetShadowGlyphImage",
        "sceFontGetShadowGlyphImage_Clip",
        "sceFontSetAltCharacterCode",
        "sceFontOpenUserFile",
    ];
    let rounds = std::env::var("NOISE").map_or(20, |rounds| rounds.parse().unwrap_or(20));
    for round in 0..rounds * 100 {
        let name = names[next() as usize % names.len()];
        let is_about_font = name.contains("Glyph") || name.ends_with("Info");
        let mut arguments = [0; 7];
        for value in &mut arguments {
            *value = match next() % 4 {
                0 => next(),
                1 => next() % 0x200,
                2 => (next() % 0x200).wrapping_neg(),
                _ => CANVAS,
            };
        }
        arguments[0] = if is_about_font { font } else { library };
        for i in 0..6 {
            let value = match next() % 4 {
                0 => next(),
                1 => 1 << (next() % 32),
                2 => (next() % 0x1000).wrapping_neg(),
                _ => next() % 0x1000,
            };
            // The format is often one that there is.
            let value = if i == 0 && round % 8 > 0 {
                value % 5
            } else {
                value
            };
            desk.console.write_word(CANVAS + 4 * i, value);
        }
        desk.call(name, &arguments);
    }
}

/// As PPSSPP answers the same calls.
#[test]
fn a_library_opens_so_many_different_fonts_and_each_four_times() {
    let cases: [(u32, &[u32], usize); 6] = [
        (0, &[1], 0),
        (1, &[1, 1, 1, 1, 1], 4),
        (4, &[1, 1, 2, 3, 4, 5], 5),
        (4, &[2, 2, 1, 1, 1, 1, 1], 6),
        (3, &[1, 1, 2, 2, 3, 3, 1, 1, 1], 8),
        (9, &[1, 1, 1, 1, 1], 4),
    ];
    for (most, numbers, good) in cases {
        let (mut desk, _) = desk();
        desk.console.write_word(DATA + 4, most);
        let library = desk.call("sceFontNewLib", &[DATA, ERROR]);
        let mut open = |number| {
            let uid = desk.call("sceFontOpen", &[library, number, 0, ERROR]);
            (uid, desk.console.read_word(ERROR))
        };
        let fonts: Vec<_> = numbers.iter().map(|&number| open(number)).collect();
        assert!(fonts[..good]
            .iter()
            .all(|&(uid, error)| uid != 0 && error == 0));
        assert_eq!(fonts[good..], [(0, super::TOO_MANY)], "{most} {numbers:?}");
        for (a, font) in numbers[..good].iter().zip(&fonts) {
            for (b, other) in numbers.iter().zip(&fonts[..good]) {
                assert_eq!(a == b, font == other);
            }
        }
    }
    // There is room as soon as it was closed as often as it was opened.
    let (mut desk, _) = desk();
    desk.console.write_word(DATA + 4, 1);
    let library = desk.call("sceFontNewLib", &[DATA, ERROR]);
    let font = open(&mut desk, library, 1);
    assert_eq!(open(&mut desk, library, 1), font);
    desk.call("sceFontClose", &[font]);
    assert_eq!(desk.call("sceFontGetFontInfo", &[font, TO]), 0);
    assert_eq!(desk.call("sceFontOpen", &[library, 3, 0, ERROR]), 0);
    desk.call("sceFontClose", &[font]);
    open(&mut desk, library, 3);
}

#[test]
fn nothing_is_written_to_nowhere() {
    let (mut desk, library) = desk();
    let font = open(&mut desk, library, 1);
    for (name, first, second) in [
        ("sceFontGetFontInfo", font, 0),
        ("sceFontGetFontList", library, 0),
        ("sceFontGetNumFontList", library, 0),
        ("sceFontGetFontInfoByIndexNumber", library, 0),
        ("sceFontGetCharInfo", font, 65),
        ("sceFontGetCharImageRect", font, 65),
        ("sceFontGetCharGlyphImage", font, 65),
    ] {
        assert_eq!(
            desk.call(name, &[first, second, 0]),
            super::BAD_ARGUMENT,
            "{name}"
        );
    }
}
