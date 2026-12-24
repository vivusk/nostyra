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

/// Pan Docs says that the blocks to go can still be read after a stop, which would be 0x82
/// here. Real consoles show 0x80: SameSuite's dma/hdma_lcd_off and dma/hdma_mode0, which their
/// author confirmed on CGB-B, CGB-D and AGS-001, write 0 while 0x02 is read. So the register
/// takes what is written. They only write 0; the 0x05 here is a conclusion, not measured.
#[test]
fn a_stopped_copy_shows_the_length_written_to_stop_it() {
    for lcd_on in [false, true] {
        for (value, shown) in [(0x00, 0x80), (0x05, 0x85)] {
            let mut console = color();
            if lcd_on {
                wait_for(&mut console, 20, 0);
            } else {
                write(&mut console, 0x40, 0x11);
            }
            write(&mut console, 0x55, 0x83);
            step(&mut console);
            assert_eq!(read(&mut console, 0x55), 0x02);
            write(&mut console, 0x55, value);
            assert_eq!(read(&mut console, 0x55), shown, "LCD on: {lcd_on}");
            // It has really stopped: the target stays behind the first block.
            console.run_frame(0, true);
            assert_eq!(read(&mut console, 0x55), shown, "LCD on: {lcd_on}");
            assert_eq!(console.bus.block_copy.target & 0x1FFF, 0x10);
        }
    }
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

/// `change` runs after every block. Every line has to get one block, right after drawing.
fn check_blocks(name: &str, mut change: impl FnMut(&mut Console, u8)) {
    let mut console = color();
    write(&mut console, 0x4A, 0);
    write(&mut console, 0x4B, 80);
    write(&mut console, 0x55, 0xBF);
    console.bus.frame_end = u64::MAX;
    for line in 0..64 {
        // The last moment at which the line is still being drawn, and its real end.
        let mut end = 0;
        wait_until(&mut console, |c| {
            let clock = c.bus.clock;
            c.bus.ppu.advance(clock);
            if c.bus.ppu.beam.line == line && !c.bus.ppu.is_hblank(clock) {
                end = c.bus.ppu.beam.start + c.bus.ppu.draw_end(line);
            }
            read(c, 0x55) != 0x3F - line
        });
        assert_eq!(console.bus.ppu.beam.line, line, "{name}");
        // The block took 36 clocks, and an instruction may have been running.
        let late = console.bus.clock - 36 - end;
        assert!((1..16).contains(&late), "{name}, line {line}: {late}");
        change(&mut console, line);
    }
    assert_eq!(read(&mut console, 0x55), 0xFF, "{name}");
}

#[test]
fn every_line_gets_one_block_whatever_changes_in_the_pause() {
    check_blocks("nothing", |_, _| {});
    check_blocks("fine scroll", |c, line| write(c, 0x43, 7 * (!line & 1)));
    check_blocks("window", |c, line| {
        write(c, 0x40, if line % 3 == 0 { 0xB1 } else { 0x91 });
    });
    check_blocks("sprites", |c, line| {
        if line == 0 {
            write(c, 0x40, 0x93);
        }
        let clock = c.bus.clock;
        for sprite in 0..10 {
            let y = if line % 2 == 0 { line + 17 } else { 0 };
            c.bus.write(0xFE00 + 4 * sprite, y, clock);
            c.bus.write(0xFE01 + 4 * sprite, 16 * sprite as u8, clock);
        }
    });
}

/// The window of this picture says nothing about line 0 of the next one.
#[test]
fn the_first_block_of_a_picture_comes_right_after_drawing() {
    let mut console = color();
    for (register, value) in [(0x4A, 50), (0x4B, 7), (0x40, 0xB1)] {
        write(&mut console, register, value);
    }
    wait_for(&mut console, 143, 3);
    write(&mut console, 0x55, 0x85);
    wait_for(&mut console, 0, 3);
    assert_eq!(read(&mut console, 0x55), 4);
    let clock = console.bus.clock;
    let end = console.bus.ppu.draw_end(0);
    assert_eq!(
        console.bus.ppu.next_hblank(clock),
        console.bus.block_copy.next
    );
    assert_eq!(
        console.bus.ppu.beam.start + end + 1,
        console.bus.block_copy.next
    );
}
