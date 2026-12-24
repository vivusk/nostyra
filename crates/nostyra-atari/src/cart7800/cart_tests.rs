//! What kind of cartridge a file is for, and what each kind shows where.

use super::header::{is_for_7800, parse, Board, Layout, Low};
use super::Memory;

const KIB: usize = 1024;

/// Each 4 KiB are filled with their number; signed, as every cartridge is.
fn program(kib: usize) -> Vec<u8> {
    let mut rom: Vec<u8> = (0..kib * KIB).map(|at| (at >> 12) as u8).collect();
    let end = rom.len();
    rom[end - 8..].copy_from_slice(&[0xFF, 0x47, 0, 0xF0, 0, 0xF0, 0, 0xF0]);
    rom
}

fn with_header(kind: u16, kib: usize) -> Vec<u8> {
    let mut file = vec![0; 128];
    file[1..10].copy_from_slice(b"ATARI7800");
    file[53..55].copy_from_slice(&kind.to_be_bytes());
    file.extend(program(kib));
    file
}

fn layout(file: &[u8]) -> Option<Layout> {
    parse(file).map(|(_, layout)| layout)
}

fn cart(kind: u16, kib: usize) -> Memory {
    let file = with_header(kind, kib);
    let (rom, layout) = parse(&file).unwrap();
    Memory::new(rom, layout)
}

/// What is at $4000, $6000 and so on.
fn parts(memory: &Memory) -> [u8; 6] {
    [0x4000, 0x6000, 0x8000, 0xA000, 0xC000, 0xE000].map(|at| memory.read(at))
}

#[test]
fn files_for_the_7800_are_told_from_those_for_the_2600() {
    assert!(is_for_7800(&program(48)));
    assert!(is_for_7800(&with_header(0, 16)));
    assert!(is_for_7800(include_bytes!(
        "../../../../test-assets/roms/nostyra-test-7800.bin"
    )));
    assert!(!is_for_7800(include_bytes!(
        "../../../../test-assets/roms/nostyra-test.a26"
    )));
    assert!(!is_for_7800(&[0xFF; 0x4000]));
    // Signed from $4000 on, but it only begins at $C000.
    assert!(!is_for_7800(&program(16)));
    assert!(!is_for_7800(&[0x47; 5]));
}

#[test]
fn unknown_cartridges_are_refused() {
    // SOUPER, bank sets, RAM that only the picture chip reads.
    for kind in [1 << 12, 1 << 13 | 2, 1 << 14 | 2] {
        assert_eq!(layout(&with_header(kind, 128)), None, "{kind:X}");
    }
    assert_eq!(layout(&with_header(1 << 8, 48)), None);
    assert_eq!(layout(&with_header(0, 2)), None);
    assert_eq!(layout(&with_header(2, 1040)), None);
    assert_eq!(layout(&[]), None);
}

#[test]
fn programs_without_a_header_show_what_they_are_for() {
    let with_code = |kib: usize, code: &[u8]| {
        let mut rom = program(kib);
        rom[0x100..][..code.len()].copy_from_slice(code);
        layout(&rom).unwrap()
    };
    assert_eq!(with_code(48, &[]).board, Board::Flat);
    assert_eq!(with_code(64, &[]).board, Board::Absolute);
    let plain = with_code(128, &[]);
    assert_eq!(
        (plain.board, plain.low),
        (Board::SuperGame, Low::LastButOne)
    );
    assert_eq!(with_code(144, &[]).low, Low::Extra);
    let switches = [0x8D, 0x80, 0xFF, 0x8D, 0x81, 0xFF, 0x8D, 0x82, 0xFF];
    assert_eq!(with_code(128, &switches).board, Board::Activision);
    let sound = [0x8D, 0x0F, 0x40, 0x8D, 0x01, 0x40];
    assert_eq!(with_code(32, &sound).pokey, Some(0x4000));
    assert_eq!(with_code(128, &sound).pokey, Some(0x4000));
    assert_eq!(with_code(128, &sound).low, Low::Nothing);
}

#[test]
fn headers_say_where_the_sound_chip_is() {
    for (kind, address) in [
        (1, 0x4000),
        (1 << 6, 0x450),
        (1 << 10, 0x440),
        (1 << 15, 0x800),
    ] {
        assert_eq!(layout(&with_header(kind, 32)).unwrap().pokey, Some(address));
    }
}

#[test]
fn banks_are_where_each_board_has_them() {
    assert_eq!(parts(&cart(0, 48)), [0, 2, 4, 6, 8, 10]);

    let mut super_game = cart(1 << 1 | 1 << 4, 128);
    super_game.write(0x9ABC, 3);
    assert_eq!(parts(&super_game), [24, 26, 12, 14, 28, 30]);
    super_game.write(0xC000, 1);
    assert_eq!(parts(&super_game)[2], 12);
    super_game.reset();
    assert_eq!(parts(&super_game)[2], 0);

    let mut nine_banks = cart(1 << 1 | 1 << 3, 144);
    nine_banks.write(0x8000, 2);
    assert_eq!(parts(&nine_banks), [0, 2, 12, 14, 32, 34]);

    // Files name these two boards both ways round.
    for kind in [1 << 8, 1 << 9] {
        let mut activision = cart(kind, 128);
        activision.write(0xFF85, 0);
        assert_eq!(parts(&activision), [26, 24, 30, 20, 22, 28]);
        let mut absolute = cart(kind, 64);
        absolute.write(0x8000, 2);
        assert_eq!(parts(&absolute), [4, 6, 8, 10, 12, 14]);
        absolute.write(0x8000, 1);
        assert_eq!(parts(&absolute), [0, 2, 8, 10, 12, 14]);
    }
}

#[test]
fn cartridge_ram_keeps_what_is_written() {
    let mut banked = cart(1 << 1 | 1 << 5, 128);
    banked.write(0x4567, 1);
    banked.write(0x8000, 0x20);
    assert_eq!(banked.read(0x4567), 0);
    banked.write(0x4567, 2);
    banked.write(0x8000, 0);
    assert_eq!(banked.read(0x4567), 1);

    let mut mirrored = cart(1 << 1 | 1 << 7, 128);
    mirrored.write(0x4567, 5);
    assert_eq!(mirrored.read(0x6567), 5);
}

#[test]
fn achievements_see_the_address_space() {
    let mut cart = cart(1 << 1, 128);
    // The console's RAM shows in the first pages and, half of it, three times more.
    cart.write(0x2045, 7);
    assert_eq!([0x45, 0x2845, 0x3845].map(|at| cart.read(at)), [7; 3]);
    cart.write(0x1800, 9);
    cart.write(0x8000, 5);
    cart.finish_frame();
    let view = cart.view();
    assert_eq!(view.len(), 0x1_0000);
    assert_eq!([0x45, 0x2045, 0x2845].map(|at| view[at]), [7; 3]);
    assert_eq!((view[0x1800], view[0x8000]), (9, 20));
}
