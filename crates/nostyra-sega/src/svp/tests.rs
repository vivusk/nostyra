use super::*;

const MEMORY: u32 = 0x30_0000;
const MESSAGE: u32 = 0xA1_5000;
const STATUS: u32 = 0xA1_5004;

/// A chip whose program is this; it starts at word 0x400.
fn chip(program: &[u16]) -> Box<Svp> {
    let mut rom = vec![0; 0x2_0000];
    rom[0x1C8..0x1CA].copy_from_slice(b"SV");
    for (at, word) in program.iter().enumerate() {
        rom[0x800 + at * 2..][..2].copy_from_slice(&word.to_be_bytes());
    }
    Svp::of_cartridge(&rom).unwrap()
}

/// Writes the message, the high word of A, and stops.
const SEND_A: [u16; 3] = [0x00B3, 0x4C00, 0x0000];

fn result_of(program: &[u16]) -> u16 {
    let mut program = program.to_vec();
    program.extend(SEND_A);
    let end = 0x400 + program.len() as u16 - 2;
    *program.last_mut().unwrap() = end;
    let mut chip = chip(&program);
    chip.read(MESSAGE, 100_000)
}

#[test]
fn calculations_use_the_high_word_and_set_flags() {
    // A = 0x1234; A += 0x10; A ^= 0x00FF.
    assert_eq!(result_of(&[0x0830, 0x1234, 0x9810, 0xE800, 0x00FF]), 0x12BB);
    // A = 3; do { A -= 1 } while it is not negative; A += 7.
    assert_eq!(result_of(&[0x0830, 3, 0x3801, 0x4C70, 0x402, 0x9807]), 6);
    // X = -2, Y = 0x4000: P = X * Y * 2, of which the high word is -1.
    assert_eq!(result_of(&[0x0810, 0xFFFE, 0x0820, 0x4000, 0x0037]), 0xFFFF);
}

#[test]
fn pointers_go_round_in_a_part_of_the_memory() {
    // Status 2: parts of four words. Write 5, 6 through r0 from 3 on; read the word at 0.
    let program = [0x0840, 2, 0x1803, 0x0C0C, 5, 0x0C0C, 6, 0x0600];
    assert_eq!(result_of(&program), 6);
}

#[test]
fn a_subroutine_returns() {
    // A = 1; call 0x406; A += 1; jump over it. The subroutine adds 0x20.
    let program = [
        0x0830, 1, 0x4800, 0x407, 0x9801, 0x4C00, 0x409, 0x9820, 0x0065,
    ];
    assert_eq!(result_of(&program), 0x22);
}

#[test]
fn ports_step_through_the_memory() {
    // Writing through port 4 from word 0x10 on, 32 words further each time.
    let program = [
        0x08E0, 0x0010, 0x08E0, 0x3018, 0x00C0, 0x08C0, 0x1111, 0x08C0, 0x2222,
        // A new address with the mode there was: reading completes the setting.
        0x08E0, 0x0100, 0x000E, 0x00C0, 0x08C0, 0x3333,
        // Tiles: two words of a row, then two tiles on. Only dots that are not empty count.
        0x08E0, 0x0200, 0x08E0, 0x4418, 0x00C0, 0x08C0, 0x4004, 0x08C0, 0x0550, 0x08C0, 0x6666,
        0x4C00, 0x41B,
    ];
    let mut chip = chip(&program);
    chip.write(MEMORY + 0x400, 0x9999, 0);
    chip.catch_up(100_000);
    let words = [0x10, 0x30, 0x100, 0x200, 0x201, 0x220].map(|at| chip.memory(MEMORY + at * 2));
    assert_eq!(words, [0x1111, 0x2222, 0x3333, 0x4994, 0x0550, 0x6666]);
}

#[test]
fn both_sides_see_that_a_message_has_come() {
    // Wait for a message; add one; send it back.
    let program = [
        0x0038, 0xB802, 0x4D50, 0x400, 0x003B, 0x9801, 0x00B3, 0x4C00, 0x400,
    ];
    let mut chip = chip(&program);
    assert_eq!(chip.read(STATUS, 10_000) & 3, 0);
    chip.write(MESSAGE, 0x41, 20_000);
    assert_eq!(chip.read(STATUS, 20_000) & 3, 2);
    assert_eq!(chip.read(MESSAGE, 30_000), 0x42);
    assert_eq!(chip.read(STATUS, 30_000) & 3, 1);
    assert_eq!(chip.read(STATUS, 30_000) & 3, 0);
}

#[test]
fn skipping_a_waiting_loop_ends_with_the_next_message() {
    let program = [
        0x0038, 0xB802, 0x4D50, 0x400, 0x003B, 0x9801, 0x00B3, 0x4C00, 0x400,
    ];
    let mut whole = chip(&program);
    let mut pieces = chip(&program);
    for number in 0..50 {
        let now = 1000 * (number + 1);
        for part in 1..=100 {
            pieces.catch_up(now - 1000 + part * 10);
        }
        for chip in [&mut whole, &mut pieces] {
            chip.write(MESSAGE, number as u16, now);
        }
        assert_eq!(whole.read(MESSAGE, now + 300), number as u16 + 1);
        assert_eq!(pieces.read(MESSAGE, now + 300), number as u16 + 1);
    }
}

#[test]
fn a_waiting_chip_is_where_it_would_be_without_skipping() {
    // Reads the status and does nothing for a while, for ever.
    let mut program = vec![0x0038];
    program.extend([0x0012; 20]);
    program.extend([0x4C00, 0x0400]);
    let state = |chip: &mut Svp, now: i32| {
        let mut bytes = vec![0; 0x3_0000];
        chip.sync(&mut StateCodec::save(&mut bytes, 0, 1), now);
        bytes
    };
    let (mut skipping, mut slow, mut loaded) = (chip(&program), chip(&program), chip(&program));
    for now in (0..30_000).step_by(180) {
        skipping.read(STATUS, now);
        crate::NO_SKIPPING.set(true);
        slow.read(STATUS, now);
        crate::NO_SKIPPING.set(false);
        let expected = state(&mut slow, now);
        assert!(state(&mut skipping, now) == expected, "at {now}");
        // A loaded chip does not know that it was waiting.
        loaded.read(STATUS, now);
        assert!(state(&mut loaded, now) == expected, "loaded, at {now}");
        loaded = chip(&program);
        loaded.sync(&mut StateCodec::load(&expected, 0, 1), now);
    }
}
