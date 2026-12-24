//! What the picture chip shows and reports when a program looks at it rarely, or not at all.

use crate::ppu::{Ppu, WIDTH};
use crate::ppu_timing::{FRAME, LINE, LINES, STAT_IRQ};
use crate::test_programs::{console, state, write, START};

const WHITE: u32 = 0xFF_FFFF;
const BLACK: u32 = 0;

/// The VBlank interrupt makes the picture white, a timer interrupt in the middle of the next
/// one makes it black. Nothing but the second interrupt can tell where the beam is.
#[test]
fn a_change_in_mid_picture_leaves_the_lines_above_alone() {
    let first_black_line = |reads_ly: bool| {
        // LD SP,$DFF0; LD A,5; LDH (IE),A; XOR A; LDH (IF),A; EI; HALT; NOP; JR to HALT.
        let main: &[u8] = &[
            0x31, 0xF0, 0xDF, 0x3E, 5, 0xE0, 0xFF, 0xAF, 0xE0, 0x0F, 0xFB, 0x76, 0x00, 0x18, 0xFC,
        ];
        // XOR A; LDH (BGP),A; 128 steps of 256 clocks: TIMA = $80, TAC = 7; RETI.
        let vblank: &[u8] = &[
            0xAF, 0xE0, 0x47, 0x3E, 0x80, 0xE0, 5, 0x3E, 7, 0xE0, 7, 0xD9,
        ];
        // XOR A; LDH (TAC),A; perhaps LDH A,(LY); LD A,$FF; LDH (BGP),A; RETI.
        let mut timer = vec![0xAF, 0xE0, 7];
        if reads_ly {
            timer.extend([0xF0, 0x44]);
        }
        timer.extend([0x3E, 0xFF, 0xE0, 0x47, 0xD9]);
        let jumps: [(usize, &[u8]); 2] = [(0x40, &[0xC3, 0, 2]), (0x50, &[0xC3, 0, 3])];
        let parts = [
            (START, main),
            jumps[0],
            jumps[1],
            (0x200, vblank),
            (0x300, &timer),
        ];
        let mut console = console(0, 0, false, 0x8000, &parts);
        for _ in 0..6 {
            console.run_frame(0, true);
        }
        let lines = console.picture().chunks(WIDTH);
        lines.map(|line| line[0]).position(|pixel| pixel == BLACK)
    };
    assert_eq!(first_black_line(true), Some(62));
    assert_eq!(first_black_line(false), Some(62));
}

/// With no other source on, the interrupt for a line comes once per picture, on that line.
#[test]
fn every_line_can_raise_the_interrupt_alone() {
    const BEGIN: u64 = 1 << 20;
    for lyc in 0..=255 {
        let mut ppu = Ppu::new(false);
        ppu.beam.watched = true;
        ppu.write(0x45, lyc, BEGIN);
        ppu.write(0x41, 0x40, BEGIN);
        ppu.write(0x40, 0x80, BEGIN);
        ppu.beam.raised = 0;
        let mut found = Vec::new();
        for clock in (BEGIN..BEGIN + 2 * FRAME).step_by(4) {
            ppu.run_events(clock);
            if std::mem::take(&mut ppu.beam.raised) & STAT_IRQ != 0 {
                found.push((clock + 4 - BEGIN) / LINE);
            }
        }
        let (line, lines) = (u64::from(lyc), u64::from(LINES));
        let expected = match lyc {
            // Line 0 is there from the start, and LY turns 0 already on the last line.
            0 => vec![lines - 1, 2 * lines - 1],
            _ if lyc < LINES => vec![line, lines + line],
            _ => vec![],
        };
        assert_eq!(found, expected, "LYC {lyc}");
    }
}

#[test]
fn the_panel_turns_white_even_if_the_lcd_goes_off_in_a_skipped_frame() {
    let mut console = console(0, 0, false, 0x8000, &[]);
    write(&mut console, 0x47, 0xFF);
    for _ in 0..3 {
        console.run_frame(0, true);
    }
    assert_eq!(console.picture()[0], BLACK);
    console.run_frame(0, false);
    write(&mut console, 0x40, 0x11);
    console.run_frame(0, true);
    assert!(console.picture().iter().all(|&pixel| pixel == WHITE));
}

#[test]
fn a_state_without_a_picture_shows_white() {
    let blank = || console(0, 0, false, 0x8000, &[]);
    let mut off = blank();
    write(&mut off, 0x40, 0x11);
    off.run_frame(0, true);
    let saved = state(&mut off);
    let mut console = blank();
    write(&mut console, 0x47, 0xFF);
    for _ in 0..3 {
        console.run_frame(0, true);
    }
    assert_eq!(console.picture()[0], BLACK);
    assert!(nostyra_core_kit::SavedState::load_state(
        &mut console,
        &saved
    ));
    console.run_frame(0, true);
    assert!(console.picture() == off.picture());
}

/// WX is 0 as line 20 begins, and 50 again when the window is already there.
#[test]
fn a_line_is_kept_only_with_the_window_where_it_was() {
    const BEGIN: u64 = 1 << 20;
    let mut ppu = Ppu::new(false);
    for i in 0..16 {
        ppu.write_vram(0x8010 + i, 0xFF, BEGIN);
    }
    for i in 0..0x400 {
        ppu.write_vram(0x9C00 + i, 1, BEGIN);
    }
    for (register, value) in [(0x47, 0xE4), (0x4A, 0), (0x4B, 50), (0x40, 0xF1)] {
        ppu.write(register, value, BEGIN);
    }
    let start = |frame: u64| BEGIN - 4 + frame * FRAME;
    ppu.run_events(start(1) + 145 * LINE);
    ppu.write(0x4B, 0, start(2) + 20 * LINE - 60);
    ppu.write(0x4B, 50, start(2) + 20 * LINE + 92);
    ppu.run_events(start(2) + 145 * LINE);
    let pixel = 20 * WIDTH + 10;
    assert_eq!(ppu.pixels[pixel], BLACK);
    ppu.run_events(start(3) + 145 * LINE);
    assert_eq!(ppu.pixels[pixel], WHITE);
}

/// The window is switched off just before a line's first pixel.
#[test]
fn a_skipped_line_forgets_its_window_like_a_drawn_one() {
    let after = |render: bool| {
        let mut console = console(0, 0, false, 0x8000, &[]);
        for (register, value) in [(0x4A, 0), (0x4B, 0), (0x40, 0xB1)] {
            write(&mut console, register, value);
        }
        for _ in 0..3 {
            console.run_frame(0, true);
        }
        let bus = &mut console.bus;
        let last_line = bus.ppu.beam.next_vblank - LINE;
        (bus.frame_done, bus.ppu.drawing) = (false, render);
        bus.frame_end = u64::MAX;
        bus.ppu.write(0x40, 0x91, last_line + 93);
        bus.clock = last_line + 100;
        bus.reschedule();
        while !console.bus.frame_done {
            console.step();
        }
        console.bus.sound.finish(console.bus.clock);
        state(&mut console)
    };
    assert!(after(true) == after(false));
}
