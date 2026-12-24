//! Lines that are kept from the last frame although something changed.

use crate::console::Console;
use crate::test_programs::{console, STOP};

/// Whether the next frame looks as if nothing had been kept.
fn is_up_to_date(m: &mut Console) -> bool {
    m.run_frame(0, true);
    let kept = m.picture().to_vec();
    m.ppu.forget_lines();
    m.run_frame(0, true);
    kept == m.picture()
}

#[test]
fn the_last_tile_of_a_rotated_sprite_changes() {
    let mut m = console(b"", &[STOP]);
    let clock = m.time.clock;
    m.write_io(0, 0x1040, clock); // sprites, tiles in a row
    m.write16(0x0500_0202, 0x7FFF, clock);
    for i in 0..128 {
        m.write16(0x0700_0000 + 8 * i, 0x0200, clock); // off
    }
    // At the top left, rotated by nothing, 16 by 16, tiles 61 to 64.
    for (at, value) in [(0, 0x0100), (2, 0x4000), (4, 61), (6, 0x100), (0x1E, 0x100)] {
        m.write16(0x0700_0000 + at, value, clock);
    }
    m.run_frame(0, true);
    m.run_frame(0, true);
    let clock = m.time.clock;
    for i in 0..8 {
        m.write32(0x0601_0000 + 64 * 32 + 4 * i, 0x1111_1111, clock);
    }
    assert!(is_up_to_date(&mut m));
    assert_eq!(m.picture()[10 * 240 + 10], 0xFF_FFFF);
}

#[test]
fn a_background_becomes_a_rotated_one() {
    let mut m = console(b"", &[STOP]);
    let clock = m.time.clock;
    for at in (0x20..0x30).step_by(2) {
        m.write_io(at, 0, clock);
    }
    m.write_io(0x0C, 0x0800, clock); // BG2: map at 0x4000, tiles at 0
    m.write16(0x0500_0002, 0x7FFF, clock);
    m.write32(0x0600_0020, 0x1111_1111, clock); // tile 1, line 0
    m.write16(0x0600_4000, 1, clock);
    m.write_io(0, 0x0400, clock);
    m.run_frame(0, true);
    m.run_frame(0, true);
    let clock = m.time.clock;
    m.write_io(0, 0x0401, clock);
    assert!(is_up_to_date(&mut m));
}

/// Damaged places in a state must not stop the picture or shift it.
#[test]
fn drawing_goes_on_after_any_state() {
    let mut m = console(b"", &[STOP]);
    m.run_frame(0, true);
    for next_line in [0, 100, 160, 255] {
        for next_draw in [0, u64::MAX, m.time.clock] {
            let clock = m.time.clock;
            m.ppu.damage(next_line, next_draw);
            m.ppu.repair(clock);
            // White from the middle of the next picture on: line 160 begins now.
            let half = clock + (228 - 160 + 80) * 1232;
            m.write_io(0, 0, clock);
            m.write16(0x0500_0000, 0, clock);
            m.write16(0x0500_0000, 0x7FFF, half);
            m.run_frame(0, true);
            let white = |y: usize| m.picture()[y * 240] == 0xFF_FFFF;
            assert_eq!([0, 79, 80, 159].map(white), [false, false, true, true]);
        }
    }
}
