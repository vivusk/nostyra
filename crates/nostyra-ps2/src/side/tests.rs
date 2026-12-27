//! The other computer as programs see it: a module with a thread of its own, the pads and
//! the cards on the serial port.

use super::*;
use loader::Asked;

const fn op(op: u32, s: u32, t: u32, low: u32) -> u32 {
    op << 26 | s << 21 | t << 16 | low & 0xFFFF
}

const fn jal(goal: u32) -> u32 {
    3 << 26 | goal >> 2
}

const COUNTER: u32 = 0x100;
const PARAMETERS: u32 = 0xE0;
const IMPORTS: u32 = 0xA0;
const THREAD: u32 = 0x40;
/// The functions of "thbase" by their place in the table below.
const CREATE: u32 = IMPORTS + 20;
const START: u32 = IMPORTS + 28;
const DELAY: u32 = IMPORTS + 36;

/// The file of a module whose thread counts to three, a millisecond for each.
fn module() -> Vec<u8> {
    let start = [
        op(9, 29, 29, 0u32.wrapping_sub(32)),
        op(43, 29, 31, 28),
        op(15, 0, 4, 0),
        op(9, 4, 4, PARAMETERS),
        jal(CREATE),
        0,
        op(9, 2, 4, 0),
        jal(START),
        op(9, 0, 5, 0),
        op(35, 29, 31, 28),
        op(9, 29, 29, 32),
        0x03E0_0008,
        op(9, 0, 2, 0),
    ];
    let thread = [
        op(15, 0, 16, 0),
        op(9, 16, 16, COUNTER),
        op(9, 0, 17, 3),
        // The loop.
        jal(DELAY),
        op(9, 0, 4, 1000),
        op(35, 16, 8, 0),
        0,
        op(9, 8, 8, 1),
        op(43, 16, 8, 0),
        op(9, 17, 17, 0xFFFF),
        op(5, 17, 0, 0u32.wrapping_sub(8)),
        0,
        jal(DELAY),
        op(9, 0, 4, 1000),
        op(4, 0, 0, 0u32.wrapping_sub(3)),
        0,
    ];
    let mut words = vec![0; 0x110 / 4];
    let mut put = |at: u32, part: &[u32]| {
        words[at as usize / 4..][..part.len()].copy_from_slice(part);
    };
    put(0, &start);
    put(THREAD, &thread);
    let name = |i| u32::from_le_bytes(std::array::from_fn(|k| b"thbase\0\0"[i + k]));
    put(IMPORTS, &[0x41E0_0000, 0, 0x101, name(0), name(4)]);
    for (at, number) in [(CREATE, 4), (START, 6), (DELAY, 33)] {
        put(at, &[0x03E0_0008, 0x2400_0000 | number]);
    }
    put(PARAMETERS, &[1 << 25, 0, THREAD, 0x400, 0x20]);

    let places = [
        (0x08, 5),
        (0x0C, 6),
        (0x10, 4),
        (0x1C, 4),
        (THREAD, 5),
        (THREAD + 4, 6),
        (THREAD + 12, 4),
        (THREAD + 48, 4),
        (PARAMETERS + 8, 2),
    ];
    let content = words.len() as u32 * 4;
    let about: Vec<u32> = vec![
        0,
        0,
        0,
        content,
        0,
        0,
        u32::from_le_bytes(*b"\x01\x01co"),
        { u32::from_le_bytes(*b"unt\0") },
    ];
    let (in_file, about_at) = (0x100, 0x100 + content);
    let places_at = about_at + 32;
    let mut file: Vec<u32> = vec![
        u32::from_le_bytes(*b"\x7FELF"),
        0x0001_0101,
        0,
        0,
        8 << 16 | 0xFF80,
        1,
        0,
        0x40,
        0xA0,
        0,
        32 << 16 | 52,
        40 << 16 | 2,
        1,
    ];
    file.resize(0x40 / 4, 0);
    file.extend([0x7000_0080, about_at, 0, 0, 32, 32, 4, 4]);
    file.extend([1, in_file, 0, 0, content, content + 0x20, 7, 16]);
    file.resize(0xA0 / 4, 0);
    file.extend([0, 9, 0, 0, places_at, places.len() as u32 * 8]);
    file.resize(in_file as usize / 4, 0);
    file.extend(words);
    file.extend(about);
    file.extend(places.iter().flat_map(|(at, kind)| [*at, *kind]));
    file.into_iter().flat_map(u32::to_le_bytes).collect()
}

fn on() -> Side {
    let mut side = Side::default();
    side.start_system();
    side
}

/// Cycles in a millisecond.
const MILLISECOND: u64 = 36_864;

#[test]
fn a_module_starts_and_its_thread_keeps_time() {
    let mut side = on();
    let number = side.load_module(&module(), None);
    assert_eq!(side.module_named("count"), Some(number), "{:?}", side.notes);
    side.start_module(number, "cdrom0:\\COUNT.IRX;1", b"", Asked::Nobody);
    let at = side.system.modules.iter().flatten().next().unwrap().at;
    assert_ne!(at, 0);
    let mut seen = Vec::new();
    for half in 1..10 {
        side.run_until(half * MILLISECOND / 2 + MILLISECOND / 4);
        seen.push(side.read32(at + COUNTER));
    }
    assert_eq!(seen, [0, 1, 1, 2, 2, 3, 3, 3, 3]);
}

#[test]
fn broken_modules_do_no_harm() {
    let good = module();
    let mut seed = 99u32;
    let mut random = |end: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (u64::from(seed) * end as u64 >> 32) as usize
    };
    let mut ran = 0;
    for _ in 0..400 {
        let mut file = good.clone();
        for _ in 0..=random(4) {
            let place = random(file.len());
            file[place] = random(256) as u8;
        }
        if random(8) == 0 {
            file.truncate(random(good.len()));
        }
        let mut side = on();
        let number = side.load_module(&file, None);
        side.start_module(number, "", b"", Asked::Nobody);
        side.run_until(MILLISECOND * 2);
        ran += u32::from(side.busy > 10);
    }
    assert!(ran > 200, "only {ran} ran");
}

/// Sends one exchange over a port and gives the answer, with the cycles it took.
fn exchange(side: &mut Side, port: u32, divider: u32, sent: &[u8]) -> (Vec<u8>, u64) {
    side.write_serial(0x68, 0xC);
    for byte in sent {
        side.write_serial(0x60, u32::from(*byte));
    }
    side.write_serial(port * 4 * 2 + 0x40, divider << 16);
    side.write_serial(0, port | (sent.len() as u32) << 18);
    side.write_serial(0x80, 1);
    let begun = side.now();
    side.write_serial(0x68, 1);
    while side.read_serial(0x80, 4) & 1 == 0 {
        side.run_until(side.time + 16);
        assert!(side.now() - begun < 10 * MILLISECOND);
    }
    let answer = sent.iter().map(|_| side.read_serial(0x64, 1) as u8);
    (answer.collect(), side.time - begun)
}

#[test]
fn a_pad_tells_buttons_and_sticks() {
    let mut side = on();
    side.held[0].buttons = 0xBFF7;
    side.held[0].sticks = [1, 2, 3, 4];
    let (answer, time) = exchange(&mut side, 0, 192, &[1, 0x42, 0, 0, 0]);
    assert_eq!(answer, [0xFF, 0x41, 0x5A, 0xF7, 0xBF]);
    // Forty bits at 250 kHz.
    let expected = 40 * MILLISECOND / 250;
    assert!((expected - 64..expected + 64).contains(&time), "{time}");
    for sent in [
        [1, 0x43, 0, 1, 0, 0, 0, 0, 0],
        [1, 0x44, 0, 1, 3, 0, 0, 0, 0],
        [1, 0x43, 0, 0, 0, 0, 0, 0, 0],
    ] {
        exchange(&mut side, 0, 192, &sent);
    }
    let (answer, _) = exchange(&mut side, 0, 192, &[1, 0x42, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(answer, [0xFF, 0x73, 0x5A, 0xF7, 0xBF, 1, 2, 3, 4]);
    // Nothing is in the other port.
    exchange(&mut side, 1, 192, &[1, 0x42, 0, 0, 0]);
    assert_ne!(side.read_serial(0x6C, 4) & 0xD000, 0x1000);
}

#[test]
fn a_card_keeps_what_was_written_until_it_is_erased() {
    let mut side = on();
    assert!(!side.insert_card(0, Some(vec![0; 1000])), "not a card");
    assert!(side.insert_card(0, None));
    let place = |side: &mut Side, command: u8| {
        let (answer, _) = exchange(side, 2, 2, &[0x81, command, 5, 0, 0, 0, 5, 0, 0]);
        assert_eq!(answer[7..], [0x2B, 0x55]);
    };
    let read = |side: &mut Side| {
        place(side, 0x23);
        let (answer, _) = exchange(side, 2, 2, &[0x81, 0x43, 4, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(answer[8], answer[4..8].iter().fold(0, |sum, b| sum ^ b));
        answer[4..8].to_vec()
    };
    let write = |side: &mut Side, data: [u8; 4]| {
        place(side, 0x22);
        let [a, b, c, d] = data;
        exchange(side, 2, 2, &[0x81, 0x42, 4, a, b, c, d, 0, 0, 0]);
    };
    assert!(!side.card_changed(0));
    write(&mut side, [0xF0, 1, 2, 3]);
    assert_eq!(read(&mut side), [0xF0, 1, 2, 3]);
    // Writing alone sets no bits.
    write(&mut side, [0x0F, 0xFF, 0xFF, 2]);
    assert_eq!(read(&mut side), [0, 1, 2, 2]);
    assert!(side.card_changed(0) && !side.card_changed(0));
    place(&mut side, 0x21);
    exchange(&mut side, 2, 2, &[0x81, 0x82, 0, 0]);
    assert_eq!(read(&mut side), [0xFF; 4]);
    assert_eq!(side.card(0).map(<[u8]>::len), Some(card::BYTES));
}
