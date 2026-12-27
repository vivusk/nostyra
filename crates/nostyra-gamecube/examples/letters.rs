//! Makes the letters that stand in for those in the console's own start-up chip, from
//! Noto Sans: `cargo run --release -p nostyra-gamecube --example letters` in the main
//! folder writes `assets/fonts/system-letters.yay0`, and `system-letters-japanese.yay0`
//! for the consoles of Japan.
//!
//! The layout is the one that the system library of the games reads: a head, the widths of
//! the letters, and sheets of cells with two bits a dot, in blocks of 8 by 8 dots. All of it
//! is packed as "Yay0": bits that say what follows, places to copy from, and bytes.

use encoding_rs::SHIFT_JIS;

const WIDTHS_AT: usize = 0x30;

/// Also for what the Japanese one does not have.
const LATIN: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf");

/// One of the console's two sets of letters.
struct Set {
    file: &'static [u8],
    /// What letter each cell shows.
    letters: Vec<char>,
    /// First and last code.
    codes: [usize; 2],
    cell: [usize; 2],
    sheet: [usize; 2],
    /// Dots from line to line, and those above the line the letters stand on.
    size: f32,
    above: i32,
    /// What the games read of the chip.
    room: usize,
}

fn latin() -> Set {
    Set {
        file: LATIN,
        // Between 0x7F and 0x9F are no letters.
        letters: (0x20..=0xFFu8)
            .map(|code| match code {
                0x7F..=0x9F => ' ',
                _ => code as char,
            })
            .collect(),
        codes: [0x20, 0xFF],
        cell: [22, 24],
        sheet: [512, 256],
        size: 19.0,
        above: 18,
        room: 0x3000,
    }
}

/// Shift JIS codes in a row, by lead byte and place in its row of 188: the first, how many
/// there are, and the first one's cell. So the library's table has them.
const ROWS: [(usize, usize, usize, usize); 21] = [
    (0x81, 0, 108, 0),
    (0x81, 119, 8, 108),
    (0x81, 135, 7, 116),
    (0x81, 153, 15, 123),
    (0x81, 175, 8, 138),
    (0x81, 187, 1, 146),
    (0x82, 14, 10, 147),
    (0x82, 31, 26, 157),
    (0x82, 64, 26, 183),
    (0x82, 94, 83, 209),
    (0x83, 0, 86, 292),
    (0x83, 94, 24, 378),
    (0x83, 126, 24, 402),
    (0x84, 0, 33, 426),
    (0x84, 47, 33, 459),
    (0x84, 94, 32, 492),
    (0x87, 0, 30, 713),
    (0x87, 31, 23, 743),
    (0x87, 61, 30, 766),
    // The first half of the Chinese letters, to 0x9872.
    (0x88, 94, 94, 796),
    (0x89, 0, 15 * 188 + 51, 890),
];

fn japanese() -> Set {
    let mut letters = vec![' '; 890 + 15 * 188 + 51];
    let letter = |code: &[u8]| {
        let (text, _, wrong) = SHIFT_JIS.decode(code);
        text.chars().next().filter(|_| !wrong).unwrap_or(' ')
    };
    // Letters of half the width: Latin ones and Katakana.
    for (first, last, cell) in [(0x20u8, 0x7E, 524), (0xA1, 0xDF, 619)] {
        for (i, code) in (first..=last).enumerate() {
            letters[cell + i] = letter(&[code]);
        }
    }
    for (lead, place, count, cell) in ROWS {
        for i in 0..count {
            let (row, place) = ((place + i) / 188, (place + i) % 188);
            // 0x7F is never a second byte.
            let second = 0x40 + place + usize::from(place >= 63);
            letters[cell + i] = letter(&[(lead + row) as u8, second as u8]);
        }
    }
    Set {
        file: include_bytes!("../../../assets/fonts/NotoSansJP-Letters.ttf"),
        letters,
        codes: [0x20, 0x9872],
        cell: [24, 24],
        sheet: [512, 512],
        size: 20.0,
        above: 19,
        room: 0x4_D000,
    }
}

fn pictures(set: &Set) -> Result<Vec<u8>, String> {
    let Set { cell, sheet, .. } = *set;
    let font = fontdue::Font::from_bytes(set.file, Default::default())?;
    let other = fontdue::Font::from_bytes(LATIN, Default::default())?;
    let columns = sheet[0] / cell[0];
    let rows = sheet[1] / cell[1];
    let sheets = set.letters.len().div_ceil(columns * rows);
    let sheet_at = (WIDTHS_AT + set.letters.len()).next_multiple_of(32);
    let sheet_bytes = sheet[0] * sheet[1] / 4;
    let mut out = vec![0u8; sheet_at + sheets * sheet_bytes];
    let mut widest = 0;
    for (number, &letter) in set.letters.iter().enumerate() {
        let font = if font.has_glyph(letter) {
            &font
        } else {
            &other
        };
        let (about, dots) = font.rasterize(letter, set.size);
        let width = (about.advance_width.round() as usize).min(cell[0]);
        widest = widest.max(width);
        out[WIDTHS_AT + number] = width as u8;
        let picture = sheet_at + number / (columns * rows) * sheet_bytes;
        let number = number % (columns * rows);
        let corner = [number % columns * cell[0], number / columns * cell[1]];
        let top = set.above - about.height as i32 - about.ymin;
        for (i, dark) in dots.iter().enumerate() {
            let x = i % about.width + about.xmin.max(0) as usize;
            let y = (i / about.width) as i32 + top;
            if x >= cell[0] || !(0..cell[1] as i32).contains(&y) {
                continue;
            }
            let (x, y) = (corner[0] + x, corner[1] + y as usize);
            let block = y / 8 * (sheet[0] / 8) + x / 8;
            let dot = block * 64 + y % 8 * 8 + x % 8;
            let shade = (u32::from(*dark) * 3 + 127) / 255;
            out[picture + dot / 4] |= (shade as u8) << (6 - dot % 4 * 2);
        }
    }
    let mut half = |at: usize, value: usize| {
        out[at..at + 2].copy_from_slice(&(value as u16).to_be_bytes());
    };
    for (at, value) in [
        (0x02, set.codes[0]),
        (0x04, set.codes[1]),
        (0x06, '?' as usize),
        (0x08, set.above as usize),
        (0x0A, cell[1] - set.above as usize),
        (0x0C, widest),
        (0x0E, cell[1]),
        (0x10, cell[0]),
        (0x12, cell[1]),
        (0x1A, columns),
        (0x1C, rows),
        (0x1E, sheet[0]),
        (0x20, sheet[1]),
        (0x22, WIDTHS_AT),
        (0x26, sheet_at),
    ] {
        half(at, value);
    }
    // Sizes with four bits a dot, as the games unpack them, and the four shades.
    let unpacked = (sheet[0] * sheet[1] / 2) as u32;
    out[0x14..0x18].copy_from_slice(&unpacked.to_be_bytes());
    out[0x28..0x2C].copy_from_slice(&(unpacked * sheets as u32).to_be_bytes());
    out[0x2C..0x30].copy_from_slice(&[0x00, 0x55, 0xAA, 0xFF]);
    Ok(out)
}

/// The longest piece before `at` that is the same as what follows, and how far back it is.
fn before(data: &[u8], at: usize) -> (usize, usize) {
    let longest = (data.len() - at).min(0x111);
    let mut best = (0, 0);
    for back in 1..=at.min(0x1000) {
        let same = (0..longest)
            .take_while(|&i| data[at + i] == data[at - back + i])
            .count();
        if same > best.0 {
            best = (same, back);
        }
    }
    best
}

fn pack(data: &[u8]) -> Vec<u8> {
    let (mut bits, mut places, mut bytes) = (Vec::new(), Vec::new(), Vec::new());
    let mut at = 0;
    while at < data.len() {
        let (length, back) = before(data, at);
        // A longer piece one byte later is worth more.
        let wait = length >= 3 && at + 1 < data.len() && before(data, at + 1).0 > length + 1;
        if length < 3 || wait {
            bits.push(true);
            bytes.push(data[at]);
            at += 1;
            continue;
        }
        bits.push(false);
        let place = (back - 1) as u16;
        if length < 0x12 {
            places.extend(((length as u16 - 2) << 12 | place).to_be_bytes());
        } else {
            places.extend(place.to_be_bytes());
            bytes.push((length - 0x12) as u8);
        }
        at += length;
    }
    let flags: Vec<u8> = bits
        .chunks(32)
        .flat_map(|chunk| {
            let word = (0..)
                .zip(chunk)
                .fold(0u32, |w, (i, &b)| w | u32::from(b) << (31 - i));
            word.to_be_bytes()
        })
        .collect();
    let places_at = 16 + flags.len();
    let mut out = b"Yay0".to_vec();
    for number in [data.len(), places_at, places_at + places.len()] {
        out.extend((number as u32).to_be_bytes());
    }
    out.extend(flags);
    out.extend(places);
    out.extend(bytes);
    out
}

fn main() -> Result<(), String> {
    for (set, name) in [(latin(), ""), (japanese(), "-japanese")] {
        let packed = pack(&pictures(&set)?);
        println!("{} bytes of {}", packed.len(), set.room);
        assert!(packed.len() <= set.room);
        std::fs::write(format!("assets/fonts/system-letters{name}.yay0"), packed)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
