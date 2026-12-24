//! What the picture chip makes of a list of objects, as the 7800's Software Guide has it.

use super::dma::{Line, Zone};
use crate::cart7800::header::parse;
use crate::cart7800::Memory;

const LIST: u16 = 0x1800;
const GRAPHICS: u16 = 0x2200;

/// CTRL: fetching, with each way to show the cells.
const MODE_160: u8 = 0x40;
const MODE_320B: u8 = 0x42;
const OPAQUE: u8 = 0x04;

/// A cartridge full of `byte`, with this list and these graphics in RAM.
fn memory(byte: u8, list: &[u8], graphics: &[u8]) -> Memory {
    let file = vec![byte; 0xC000];
    let (rom, layout) = parse(&file).unwrap();
    let mut memory = Memory::new(rom, layout);
    for (from, bytes) in [(LIST, list), (GRAPHICS, graphics)] {
        for (at, &byte) in bytes.iter().enumerate() {
            memory.write(from + at as u16, byte);
        }
    }
    memory
}

fn zone(control: u8) -> Zone {
    Zone {
        control,
        list: LIST,
        ..Zone::default()
    }
}

/// The first eight cells, and how long the processor stands still.
fn fetch(zone: &mut Zone, memory: &Memory) -> ([u8; 8], i32) {
    let mut line: Line = [0; 260];
    let clocks = zone.fetch(memory, Some(&mut line));
    (std::array::from_fn(|at| line[at]), clocks)
}

/// A header for `bytes` bytes of graphics at `address`.
fn short(address: u16, palette: u8, bytes: u8, place: u8) -> [u8; 4] {
    let [low, high] = address.to_le_bytes();
    [low, palette << 5 | (32 - bytes), high, place]
}

fn long(address: u16, mode: u8, palette: u8, bytes: u8, place: u8) -> [u8; 5] {
    let [low, high] = address.to_le_bytes();
    [low, 0x40 | mode, high, palette << 5 | (32 - bytes), place]
}

const FINE: u8 = 0x80;
const CHARACTERS: u8 = 0x20;

#[test]
fn later_objects_are_on_top_and_color_0_lets_through() {
    let list = [
        &short(GRAPHICS, 1, 1, 0)[..],
        &short(GRAPHICS + 1, 2, 1, 1),
        &[0, 0],
    ]
    .concat();
    let memory = memory(0, &list, &[0b01_10_11_01, 0b11_00_01_00]);
    // Palette 1's colours 1, 2, 3 and 1, and palette 2's 3 and 1 over the second and fourth.
    let expected = [4 | 1, 8 | 3, 4 | 3, 8 | 1, 0, 0, 0, 0];
    assert_eq!(fetch(&mut zone(MODE_160), &memory).0, expected);
    let opaque = fetch(&mut zone(MODE_160 | OPAQUE), &memory).0;
    assert_eq!(opaque, [4 | 1, 8 | 3, 8, 8 | 1, 8, 0, 0, 0]);
}

#[test]
fn two_fine_pixels_are_transparent_only_together() {
    let list = [
        &short(GRAPHICS, 1, 1, 0)[..],
        &long(GRAPHICS + 1, FINE, 0, 1, 0),
        &[0, 0],
    ]
    .concat();
    // The upper object's first cell has colour bits only in its lower half.
    let memory = memory(0, &list, &[0xFF, 0b00_00_10_00]);
    let below = 4 | 3;
    let in_160 = fetch(&mut zone(MODE_160), &memory).0;
    assert_eq!(in_160[..4], [below; 4]);
    let in_320 = fetch(&mut zone(MODE_320B), &memory).0;
    assert_eq!(in_320[..4], [8, below, below, below]);
}

#[test]
fn long_headers_set_the_mode_for_all_that_follow() {
    let list = [&long(GRAPHICS, FINE, 0, 1, 0)[..], &[0, 0]].concat();
    let mut zone = zone(MODE_160);
    fetch(&mut zone, &memory(0, &list, &[0]));
    assert!(zone.fine);
    let list = [&short(GRAPHICS, 4, 1, 0)[..], &[0, 0]].concat();
    let cells = fetch(&mut zone, &memory(0, &list, &[0b01_10_00_11])).0;
    // Two cells from a byte, each with half of its palette.
    assert_eq!(cells[..4], [16 | 1, 16 | 12 | 2, 0, 0]);
}

#[test]
fn characters_stand_for_bytes_of_the_last_page() {
    let list = [&long(GRAPHICS, CHARACTERS, 0, 2, 0)[..], &[0, 0]].concat();
    let mut memory = memory(0, &list, &[0x10, 0x20]);
    memory.write(0x2510, 0x55);
    memory.write(0x2511, 0xAA);
    memory.write(0x2520, 0xFF);
    // The zone's last line but one is a page further.
    let zone = |control| Zone {
        characters: 0x24,
        lines_left: 1,
        ..zone(control)
    };
    let narrow = fetch(&mut zone(MODE_160), &memory).0;
    assert_eq!(narrow, [1, 1, 1, 1, 3, 3, 3, 3]);
    let wide = fetch(&mut zone(MODE_160 | super::WIDE_CHARACTERS), &memory).0;
    assert_eq!(wide, [1, 1, 1, 1, 2, 2, 2, 2]);
}

#[test]
fn holes_are_zeros() {
    for (holes, address, is_hole) in [
        (0x40, 0x9000, true),
        (0x40, 0xA800, false),
        (0x20, 0xA800, true),
        (0x20, 0xA000, false),
        (0x60, 0x7800, false),
        (0, 0x9800, false),
    ] {
        let list = [&short(address, 0, 1, 0)[..], &[0, 0]].concat();
        let mut zone = zone(MODE_160);
        zone.holes = holes;
        let cells = fetch(&mut zone, &memory(0xFF, &list, &[])).0;
        assert_eq!(cells[0] == 0, is_hole, "{holes:X} {address:X}");
    }
}

#[test]
fn objects_take_time_from_the_processor() {
    let clocks = |list: &[u8], lines_left| {
        let list = [list, &[0, 0]].concat();
        let mut zone = zone(MODE_160 | super::WIDE_CHARACTERS);
        zone.lines_left = lines_left;
        fetch(&mut zone, &memory(0, &list, &[])).1
    };
    let nothing = clocks(&[], 1);
    assert_eq!(nothing, 16);
    // The end of a zone takes longer.
    assert_eq!(clocks(&[], 0), 24);
    let object = short(GRAPHICS, 0, 20, 0);
    assert_eq!(clocks(&object, 1), nothing + 8 + 3 * 20);
    let long = long(GRAPHICS, 0, 0, 20, 0);
    assert_eq!(clocks(&long.repeat(2), 1), nothing + 2 * (10 + 3 * 20));
    // Each character is read, and then one byte or two of its picture.
    let mut characters = long;
    characters[1] |= CHARACTERS;
    assert_eq!(
        clocks(&characters.repeat(2), 1),
        nothing + 2 * (10 + 9 * 20)
    );
    // The processor waits for its next cycle.
    let three = short(GRAPHICS, 0, 3, 0);
    assert_eq!(clocks(&three, 1), nothing + 8 + 3 * 3 + 3);
    // No list lasts longer than a line, not even one without an end.
    assert_eq!(clocks(&object.repeat(30), 1), 424);
}
