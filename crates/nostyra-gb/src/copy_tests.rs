//! Copies to video memory in the pauses between lines (HDMA).

use crate::console::Console;
use crate::test_programs::{console, read, step, write};

/// A Color a few frames after its start, at the beginning of VBlank.
fn color() -> Console {
    let mut console = console(0, 0, true, 0x8000, &[]);
    for _ in 0..3 {
        console.run_frame(0, true);
    }
    for register in 0x51..=0x54 {
        write(&mut console, register, 0);
    }
    console
}

fn wait_until(console: &mut Console, mut reached: impl FnMut(&mut Console) -> bool) {
    console.bus.frame_end = u64::MAX;
    while !reached(console) {
        step(console);
    }
}

fn wait_for(console: &mut Console, line: u8, mode: u8) {
    wait_until(console, |c| {
        read(c, 0x44) == line && read(c, 0x41) & 3 == mode
    });
}

/// What test programs for the hardware show (Gambatte's hdma_disable_display and
/// hdma_disabled_display, SameSuite's hdma_lcd_off): when the pause begins because the LCD
/// goes off, that counts for one block, and so does a start without the LCD. The copy then
/// waits, still active.
#[test]
fn one_block_goes_through_as_the_lcd_goes_off() {
    // VBlank, search, drawing.
    for (line, mode) in [(145, 1), (20, 2), (20, 3)] {
        let mut console = color();
        wait_for(&mut console, line, mode);
        write(&mut console, 0x55, 0x84);
        assert_eq!(read(&mut console, 0x55), 4);
        write(&mut console, 0x40, 0x11);
        for _ in 0..3 {
            step(&mut console);
            assert_eq!(read(&mut console, 0x55), 3, "line {line}, mode {mode}");
        }
        console.run_frame(0, true);
        assert_eq!(read(&mut console, 0x55), 3, "line {line}, mode {mode}");
    }
    // In a pause the block of the line is through already.
    let mut console = color();
    wait_for(&mut console, 20, 3);
    write(&mut console, 0x55, 0x84);
    wait_for(&mut console, 20, 0);
    step(&mut console);
    assert_eq!(read(&mut console, 0x55), 3);
    write(&mut console, 0x40, 0x11);
    console.run_frame(0, true);
    assert_eq!(read(&mut console, 0x55), 3);
}

#[test]
fn a_copy_goes_on_when_the_lcd_comes_back() {
    for started_before in [false, true] {
        let mut console = color();
        if started_before {
            write(&mut console, 0x55, 0x9F);
            write(&mut console, 0x40, 0x11);
        } else {
            write(&mut console, 0x40, 0x11);
            write(&mut console, 0x55, 0x9F);
        }
        console.run_frame(0, true);
        assert_eq!(read(&mut console, 0x55), 0x1E);
        write(&mut console, 0x40, 0x91);
        // One block at the end of each line, from the first one on.
        wait_for(&mut console, 0, 3);
        assert_eq!(read(&mut console, 0x55), 0x1E);
        wait_for(&mut console, 1, 2);
        assert_eq!(read(&mut console, 0x55), 0x1D);
        console.run_frame(0, true);
        assert_eq!(read(&mut console, 0x55), 0xFF);
    }
}
