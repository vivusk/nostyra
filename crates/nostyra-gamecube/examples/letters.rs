//! Makes the letters that stand in for those in the console's own start-up chip, from
//! Noto Sans: `cargo run -p nostyra-gamecube --example letters` in the main folder writes
//! `assets/fonts/system-letters.yay0`.
//!
//! The layout is the one that the system library of the games reads: a head, the widths of
//! the letters, and one sheet of cells with two bits a dot, in blocks of 8 by 8 dots. All
//! of it is packed as "Yay0": bits that say what follows, places to copy from, and bytes.

const FIRST: usize = 0x20;
const LAST: usize = 0xFF;
const CELL: [usize; 2] = [22, 24];
const SHEET: [usize; 2] = [512, 256];
/// Dots from line to line, and those above the line the letters stand on.
const SIZE: f32 = 19.0;
const ABOVE: i32 = 18;
const WIDTHS_AT: usize = 0x30;
const SHEET_AT: usize = 0x120;
/// What the games read of the chip.
const ROOM: usize = 0x3000;

fn letters() -> Result<Vec<u8>, String> {
    let file: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf");
    let font = fontdue::Font::from_bytes(file, Default::default())?;
    let mut out = vec![0u8; SHEET_AT + SHEET[0] * SHEET[1] / 4];
    let columns = SHEET[0] / CELL[0];
    let mut widest = 0;
    for code in FIRST..=LAST {
        // Between 0x7F and 0x9F are no letters.
        let letter = if (0x7F..0xA0).contains(&code) {
            ' '
        } else {
            code as u8 as char
        };
        let (about, dots) = font.rasterize(letter, SIZE);
        let width = (about.advance_width.round() as usize).min(CELL[0]);
        widest = widest.max(width);
        let number = code - FIRST;
        out[WIDTHS_AT + number] = width as u8;
        let corner = [number % columns * CELL[0], number / columns * CELL[1]];
        let top = ABOVE - about.height as i32 - about.ymin;
        for (i, dark) in dots.iter().enumerate() {
            let x = i % about.width + about.xmin.max(0) as usize;
            let y = (i / about.width) as i32 + top;
            if x >= CELL[0] || !(0..CELL[1] as i32).contains(&y) {
                continue;
            }
            let (x, y) = (corner[0] + x, corner[1] + y as usize);
            let block = y / 8 * (SHEET[0] / 8) + x / 8;
            let dot = block * 64 + y % 8 * 8 + x % 8;
            let shade = (u32::from(*dark) * 3 + 127) / 255;
            out[SHEET_AT + dot / 4] |= (shade as u8) << (6 - dot % 4 * 2);
        }
    }
    let mut half = |at: usize, value: usize| {
        out[at..at + 2].copy_from_slice(&(value as u16).to_be_bytes());
    };
    let below = CELL[1] - ABOVE as usize;
    for (at, value) in [
        (0x02, FIRST),
        (0x04, LAST),
        (0x06, '?' as usize),
        (0x08, ABOVE as usize),
        (0x0A, below),
        (0x0C, widest),
        (0x0E, CELL[1]),
        (0x10, CELL[0]),
        (0x12, CELL[1]),
        (0x16, SHEET[0] * SHEET[1] / 2),
        (0x1A, columns),
        (0x1C, SHEET[1] / CELL[1]),
        (0x1E, SHEET[0]),
        (0x20, SHEET[1]),
        (0x22, WIDTHS_AT),
        (0x26, SHEET_AT),
    ] {
        half(at, value);
    }
    // Sizes that need more than 16 bits, and the four shades.
    out[0x14..0x18].copy_from_slice(&(SHEET[0] as u32 * SHEET[1] as u32 / 2).to_be_bytes());
    out[0x28..0x2C].copy_from_slice(&(SHEET[0] as u32 * SHEET[1] as u32 / 2).to_be_bytes());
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
    let packed = pack(&letters()?);
    assert!(packed.len() <= ROOM, "{} bytes are too many", packed.len());
    println!("{} bytes", packed.len());
    std::fs::write("assets/fonts/system-letters.yay0", packed).map_err(|e| e.to_string())
}
