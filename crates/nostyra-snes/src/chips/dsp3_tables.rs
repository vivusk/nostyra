//! The DSP-3's data ROM, calculated. The game reads all of it at power-on.

const SIZE: usize = 1024;
/// Rows of the two triangular lookup tables, and entries in each.
const ROWS: usize = 18;
const ROW: usize = 20;
const TABLES: [usize; 2] = [0xB0, 0x218];
/// Sine entries that the chip's table has one lower or higher than the rounded value.
const SINE_BELOW: [usize; 7] = [24, 105, 114, 115, 119, 121, 122];
const SINE_ABOVE: [usize; 6] = [51, 55, 67, 75, 85, 88];
const SINE_AT: usize = 0x2B;

const HEAD: [u16; 19] = [
    0x000, 0x00F, 0x400, 0x200, 0x140, 0x400, 0x200, 0x040, 0x07D, 0x07E, 0x07E, 0x07B, 0x07C,
    0x07D, 0x07B, 0x07C, 0x002, 0x020, 0x030,
];
const AFTER_SINE: [u16; 5] = [0x02B, 0x07F, 0x020, 0x0FF, 0xFF00];
const TAIL: [u16; 26] = [
    0x154, 0x218, 0x110, 0x0B0, 0x0CC, 0x0B0, 0x088, 0x0B0, 0x044, 0x0B0, 0x000, 0x0B0, 0x0FE,
    0xFF07, 0x002, 0x0FF, 0x0F8, 0x007, 0x0FE, 0x0EE, 0x7FF, 0x200, 0x0EF, 0xF800, 0x700, 0x0EE,
];
/// Steps between cells of a hexagonal board from $39A on; each is one of -1, 0 and 1.
const STEPS: [i8; 51] = [
    -1, -1, -1, 0, 0, 1, 1, 1, 1, 0, 0, -1, -1, -1, -1, 0, 0, 1, 1, 1, 1, 0, 0, -1, -1, 0, -1, 1,
    0, 1, 1, 0, 0, -1, -1, -1, -1, 0, -1, 1, 0, 1, 1, 0, 0, -1, -1, -1, 0, 0, 0,
];
/// First entry of each table row relative to its first index.
const ROW_STARTS: [i16; ROWS] = [
    -66, -63, -59, -54, -48, -41, -33, -24, -14, -3, -57, -44, -30, -15, -53, -36, -18, -18,
];

pub fn data_rom() -> Box<[u16; SIZE]> {
    // Unused entries at the end read as erased.
    let mut rom = Box::new([0xFFFF; SIZE]);
    for bit in 0..16 {
        rom[bit] = 0x8000 >> bit;
    }
    for bit in 0..8 {
        rom[0x10 + bit] = 2 << bit;
    }
    rom[0x18..0x18 + HEAD.len()].copy_from_slice(&HEAD);
    for i in 0..128 {
        let sine = (i as f64 * std::f64::consts::PI / 64.0).sin() * 256.0;
        let value = sine.round() as i16 + i16::from(SINE_ABOVE.contains(&i))
            - i16::from(SINE_BELOW.contains(&i));
        rom[SINE_AT + i] = value as u16;
    }
    // The first table entry overwrites the last of these.
    rom[SINE_AT + 128..][..AFTER_SINE.len()].copy_from_slice(&AFTER_SINE);
    for (table, at) in TABLES.into_iter().enumerate() {
        let end_shift = table as i16 * -408;
        let mut index = 0;
        for (row, start) in ROW_STARTS.into_iter().enumerate() {
            let cells = &mut rom[at + row * ROW..][..ROW];
            cells.fill(0);
            // The numbering starts again when a table's worth of cells is full.
            if matches!(row, 11 | 15) {
                index = 0;
            }
            cells[0] = start as u16;
            for cell in &mut cells[1..row + 2] {
                *cell = index as u16;
                index += 1;
            }
            let end = index - 1 + 68 - row as i16 + end_shift;
            if let Some(cell) = cells.get_mut(row + 2) {
                *cell = end as u16;
            }
        }
    }
    rom[0x380..0x380 + TAIL.len()].copy_from_slice(&TAIL);
    for (cell, step) in rom[0x39A..].iter_mut().zip(STEPS) {
        *cell = i16::from(step) as u16;
    }
    for i in 0..5 {
        rom[0x3CD + i] = 0x44 * (i as u16 + 1);
    }
    rom
}
