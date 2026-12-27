//! The main processor's program: the work of a game's logic, then a list for the
//! graphics, every field.

const PROGRAM: u32 = 0x10_0000;
const OBJECTS: u32 = 0x20_0000;
const RESULTS: u32 = 0x100_0000;

pub const fn i(kind: u32, t: u32, s: u32, value: i32) -> u32 {
    kind << 26 | s << 21 | t << 16 | value as u32 & 0xFFFF
}
pub const fn r(function: u32, d: u32, s: u32, t: u32) -> u32 {
    s << 21 | t << 16 | d << 11 | function
}
pub const fn shift(function: u32, d: u32, t: u32, by: u32) -> u32 {
    t << 16 | d << 11 | by << 6 | function
}
const fn single(function: u32, d: u32, s: u32, t: u32) -> u32 {
    17 << 26 | 16 << 21 | t << 16 | s << 11 | d << 6 | function
}
/// A vector instruction for all four fields.
const fn vector(d: u32, s: u32, t: u32, number: u32) -> u32 {
    let low = if number < 60 {
        d << 6 | number
    } else {
        60 | number & 3 | ((number - 64) >> 2) << 6
    };
    18 << 26 | 1 << 25 | 15 << 21 | t << 16 | s << 11 | low
}
const fn media(group: u32, d: u32, s: u32, t: u32, number: u32) -> u32 {
    28 << 26 | s << 21 | t << 16 | d << 11 | number << 6 | group
}

const SRC: u32 = 4;
const DST: u32 = 5;
const LEFT: u32 = 6;

/// One object: 128 bytes in, 128 bytes out.
fn object(code: &mut Vec<u32>, small: u32) {
    // Two matrices multiplied.
    for n in 0..4 {
        code.push(i(54, 1 + n, SRC, n as i32 * 16));
    }
    for n in 0..4 {
        code.push(i(54, 5 + n, SRC, 64 + n as i32 * 16));
    }
    for n in 0..4 {
        let t = 5 + n;
        code.extend([
            vector(0, 1, t, 88),
            vector(0, 2, t, 73),
            vector(0, 3, t, 74),
            vector(10 + n, 4, t, 11),
        ]);
    }
    for n in 0..4 {
        code.push(i(62, 10 + n, DST, n as i32 * 16));
    }
    // Single numbers: a distance, a comparison, a sum that keeps on.
    code.extend([
        i(49, 1, SRC, 0),
        i(49, 2, SRC, 4),
        i(49, 3, SRC, 8),
        i(49, 4, SRC, 64),
        i(49, 5, SRC, 68),
        i(49, 6, SRC, 72),
        single(1, 1, 1, 4),
        single(1, 2, 2, 5),
        single(1, 3, 3, 6),
        single(26, 0, 1, 1),
        single(30, 0, 2, 2),
        single(28, 7, 3, 3),
        single(4, 8, 0, 7),
        single(52, 0, 8, 20),
        17 << 26 | 8 << 21 | 1 << 16 | 4, // bc1t
        single(0, 9, 7, 21),
        single(3, 9, 1, 9),
        single(0, 21, 21, 9),
        single(5, 21, 21, 0),
        i(57, 8, DST, 64),
        i(57, 9, DST, 68),
    ]);
    // Integers: a hash, bits, a small table.
    code.extend([
        i(35, 8, SRC, 0),
        i(35, 9, SRC, 20),
        r(33, 10, 8, 9),
        shift(0, 11, 10, 5),
        r(38, 10, 10, 11),
        shift(2, 11, 10, 7),
        r(33, 10, 10, 11),
        i(12, 12, 10, 0xFF),
        shift(0, 12, 12, 2),
        r(33, 12, 12, 16),
        i(35, 13, 12, 0),
        i(9, 13, 13, 1),
        i(43, 13, 12, 0),
        r(42, 14, 8, 9),
        i(4, 0, 14, 3),
        i(37, 15, SRC, 30),
        r(35, 17, 17, 15),
        i(41, 17, DST, 74),
        r(33, 17, 17, 14),
        i(36, 15, SRC, 45),
        i(40, 15, DST, 77),
        i(11, 14, 15, 100),
        r(11, 18, 15, 14),
        i(55, 2, SRC, 40),
        r(45, 3, 2, 17),
        i(63, 3, DST, 80),
    ]);
    // A call.
    code.extend([3 << 26 | small >> 2, r(45, 7, 10, 0)]);
    // Whole registers.
    code.extend([
        i(30, 2, SRC, 16),
        i(30, 3, SRC, 80),
        media(8, 2, 2, 3, 4),
        media(8, 3, 3, 2, 22),
        media(9, 2, 2, 3, 18),
        i(31, 2, DST, 96),
        i(31, 3, DST, 112),
    ]);
}

/// How the picture is shown.
pub struct Screen {
    pub interlaced: i32,
    pub mode: i32,
    /// Each field shows all lines, not every other one.
    pub whole: i32,
    pub display: u64,
    pub second: Option<u64>,
}

/// 640 by 448, one circuit.
pub const USUAL: Screen = Screen {
    interlaced: 1,
    mode: 2,
    whole: 0,
    display: 636 | 50 << 12 | 3 << 23 | 2559 << 32 | 447 << 44,
    second: None,
};

/// Has the system set the screen up, and shows a picture from the beginning of the
/// graphics memory.
pub fn set_up(code: &mut Vec<u32>, screen: &Screen) {
    let high = |t, at: u32| i(15, t, 0, (at >> 16) as i32);
    // The system sets the screen up: 525 lines in two fields, each with its own lines.
    // Nothing is to interrupt the program afterwards. Then all units begin anew.
    code.extend([
        i(9, 4, 0, screen.interlaced),
        i(9, 5, 0, screen.mode),
        i(9, 6, 0, screen.whole),
        i(9, 3, 0, 2),
        12,
        16 << 26 | 16 << 21 | 57, // di
        high(20, 0x1000_0000),
        i(9, 8, 0, 1),
        i(9, 9, 0, 0x200),
        i(43, 8, 20, 0x3000),
        i(43, 8, 20, 0x3C10),
        18 << 26 | 6 << 21 | 9 << 16 | 28 << 11, // ctc2
        i(13, 20, 20, 0xE000u16 as i16 as i32),
        i(43, 8, 20, 0),
        high(21, 0x1200_0000),
    ]);
    let first = if screen.second.is_some() {
        0xFF67
    } else {
        0xFF65
    };
    for (at, value) in [
        (0x00, first),
        (0x70, 10 << 9),
        (0x80, screen.display),
        (0x90, 10 << 9),
        (0xA0, screen.second.unwrap_or(0)),
        (0xE0, 0u64),
    ] {
        code.extend([
            i(15, 8, 0, (value >> 48) as i32),
            i(13, 8, 8, (value >> 32) as i32),
            shift(56, 8, 8, 16),
            i(13, 8, 8, (value >> 16) as i32),
            shift(56, 8, 8, 16),
            i(13, 8, 8, value as i32),
            i(63, 8, 21, at),
        ]);
    }
}

/// The program's parts, each with its place, and where it begins.
pub fn build(objects: u32, list: u32) -> (Vec<(u32, Vec<u32>)>, u32) {
    // A small function first: mixes a number in a short loop.
    let mut code = vec![
        i(9, 2, 0, 4),
        r(33, 3, 0, 7),
        shift(0, 3, 3, 1),
        r(38, 3, 3, 7),
        i(9, 2, 2, -1),
        i(5, 0, 2, -4),
        r(33, 3, 3, 2),
        r(8, 0, 31, 0),
        i(43, 3, DST, 88),
    ];
    let start = PROGRAM + code.len() as u32 * 4;
    let high = |t, at: u32| i(15, t, 0, (at >> 16) as i32);
    set_up(&mut code, &USUAL);
    code.extend([
        // The table, a limit, and D1's registers.
        high(16, 0x60_0000),
        high(20, 0x1000_9000),
        i(13, 20, 20, 0x9000u16 as i16 as i32),
        high(21, 0x1200_0000),
        i(9, 22, 0, 8),
        high(8, 0x4080_0000),
        17 << 26 | 4 << 21 | 8 << 16 | 20 << 11,
        17 << 26 | 4 << 21 | 21 << 11,
    ]);
    let frame = code.len();
    code.extend([
        high(SRC, OBJECTS),
        high(DST, RESULTS),
        i(13, LEFT, 0, objects as i32),
    ]);
    let begin = code.len();
    object(&mut code, PROGRAM);
    let to = |code: &mut Vec<u32>, kind, t, s, goal: usize| {
        let distance = goal as i32 - code.len() as i32 - 1;
        code.push(i(kind, t, s, distance));
    };
    code.push(i(9, LEFT, LEFT, -1));
    code.push(i(9, SRC, SRC, 64));
    to(&mut code, 5, 0, LEFT, begin);
    code.push(i(9, DST, DST, 128));
    // Waits for the last list, sends the next one.
    let wait = code.len();
    code.extend([i(35, 8, 20, 0), i(12, 8, 8, 0x100)]);
    to(&mut code, 5, 0, 8, wait);
    code.extend([
        0,
        high(8, list),
        i(43, 8, 20, 0x30),
        i(43, 0, 20, 0x20),
        i(9, 8, 0, 0x105),
        i(43, 8, 20, 0),
    ]);
    // Waits for the picture's end.
    let picture = code.len();
    code.extend([i(55, 8, 21, 0x1000), i(12, 8, 8, 8)]);
    to(&mut code, 4, 0, 8, picture);
    code.push(0);
    code.push(i(63, 22, 21, 0x1000));
    to(&mut code, 4, 0, 0, frame);
    code.push(0);

    let mut seed = 99u32;
    let numbers = (0..(objects + 1) * 16).map(|_| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((seed >> 8) as f32 / (1 << 23) as f32 - 1.0).to_bits()
    });
    let numbers = numbers.collect();
    (vec![(PROGRAM, code), (OBJECTS, numbers)], start)
}

/// A program file with these parts.
pub fn file(parts: &[(u32, Vec<u32>)], entry: u32) -> Vec<u8> {
    let count = parts.len() as u32;
    let mut at = 52 + count * 32;
    let mut words = vec![
        0x464C_457F,
        0x0001_0101,
        0,
        0,
        8 << 16 | 2,
        1,
        entry,
        52,
        0,
        0x2092_4001,
        32 << 16 | 52,
        count,
        0,
    ];
    for (to, part) in parts {
        let size = part.len() as u32 * 4;
        words.extend([1, at, *to, *to, size, size, 7, 16]);
        at += size;
    }
    words.extend(parts.iter().flat_map(|(_, part)| part));
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}
