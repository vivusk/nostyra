//! What the picture chip shows and reports when a program looks at it rarely, or not at all.

use crate::ppu::{Ppu, WIDTH};
use crate::ppu_timing::{FRAME, LINE, LINES, STAT_IRQ};
use crate::test_programs::{console, START};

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
