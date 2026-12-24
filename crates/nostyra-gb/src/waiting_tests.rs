//! Programs that wait, once with their loops skipped and once run instruction by
//! instruction: everything a state holds has to be the same after every frame.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use crate::cartridge::Cartridge;
use crate::console::Console;
use crate::test_programs::{console, run_frame_slowly, state, START};

fn compare(name: &str, mut skipping: Console, mut slow: Console, frames: u32) {
    for frame in 0..frames {
        let buttons = if frame % 40 < 4 { 0x90 } else { 0 };
        skipping.run_frame(buttons, frame % 3 != 0);
        run_frame_slowly(&mut slow, buttons);
        let (a, b) = (state(&mut skipping), state(&mut slow));
        let differs = a.iter().zip(&b).position(|(a, b)| a != b);
        assert_eq!(differs, None, "{name}, frame {frame}: first different byte");
    }
}

/// The routine at 0x3000 writes DIV, TIMA and LY to the next places in work RAM (HL).
const NOTE: [u8; 12] = [
    0xF0, 0x04, 0x22, 0xF0, 0x05, 0x22, 0xF0, 0x44, 0x22, 0xCB, 0xA4, 0xC9,
];

fn waiting(body: &[u8], color: bool) -> Console {
    // LD SP,$DFF0; LD HL,$C000; LD A,5; LDH (TAC),A; LD A,$48; LDH (STAT),A; LD A,60;
    // LDH (LYC),A; LD A,$1F; LDH (IE),A.
    let mut program = vec![
        0x31, 0xF0, 0xDF, 0x21, 0x00, 0xC0, 0x3E, 5, 0xE0, 0x07, 0x3E, 0x48, 0xE0, 0x41, 0x3E, 60,
        0xE0, 0x45, 0x3E, 0x1F, 0xE0, 0xFF,
    ];
    let again = START + program.len();
    program.extend(body);
    // CALL note, JP again.
    program.extend([0xCD, 0x00, 0x30, 0xC3, again as u8, (again >> 8) as u8]);
    // PUSH AF; LDH A,(LY); LDH ($90),A; POP AF; RETI.
    let handler: &[u8] = &[0xF5, 0xF0, 0x44, 0xE0, 0x90, 0xF1, 0xD9];
    let mut parts = vec![(START, &program[..]), (0x3000, &NOTE)];
    parts.extend([0x40, 0x48, 0x50, 0x58, 0x60].map(|vector| (vector, handler)));
    console(0, 0, color, 0x8000, &parts)
}

#[test]
fn skipped_waits_end_exactly_on_time() {
    let programs: [(&str, &[u8]); 13] = [
        // LDH A,(LY); CP 100; JR NZ.
        ("LY", &[0xF0, 0x44, 0xFE, 100, 0x20, 0xFA]),
        // LDH A,(STAT); AND 3; JR NZ.
        ("STAT", &[0xF0, 0x41, 0xE6, 3, 0x20, 0xFA]),
        // LDH A,(IF); AND 1; JR Z; XOR A; LDH (IF),A.
        ("IF", &[0xF0, 0x0F, 0xE6, 1, 0x28, 0xFA, 0xAF, 0xE0, 0x0F]),
        // LDH A,(DIV); CP $80; JR NZ.
        ("DIV", &[0xF0, 0x04, 0xFE, 0x80, 0x20, 0xFA]),
        // LDH A,(TIMA); AND $20; JR Z.
        ("TIMA", &[0xF0, 0x05, 0xE6, 0x20, 0x28, 0xFA]),
        // XOR A; LDH (SB),A; LD A,$81; LDH (SC),A; LDH A,(SB); AND 4; JR Z.
        (
            "SB",
            &[
                0xAF, 0xE0, 1, 0x3E, 0x81, 0xE0, 2, 0xF0, 1, 0xE6, 4, 0x28, 0xFA,
            ],
        ),
        // LD A,($9000); INC A; JR NZ; the same with JR Z.
        (
            "video memory",
            &[
                0xFA, 0, 0x90, 0x3C, 0x20, 0xFA, 0xFA, 0, 0x90, 0x3C, 0x28, 0xFA,
            ],
        ),
        // LD A,($FE00) the same way.
        (
            "sprites",
            &[
                0xFA, 0, 0xFE, 0x3C, 0x20, 0xFA, 0xFA, 0, 0xFE, 0x3C, 0x28, 0xFA,
            ],
        ),
        // LD B,200; DEC B; JR NZ.
        ("short delay", &[0x06, 200, 0x05, 0x20, 0xFD]),
        // LD A,1; OR A; LD C,0; JR to the JR NZ: 256 rounds.
        (
            "delay from zero",
            &[0x3E, 1, 0xB7, 0x0E, 0, 0x18, 1, 0x0D, 0x20, 0xFD],
        ),
        // LD BC,5000; DEC BC; LD A,B; OR C; JR NZ.
        (
            "long delay",
            &[0x01, 0x88, 0x13, 0x0B, 0x78, 0xB1, 0x20, 0xFB],
        ),
        // EI; HALT; NOP.
        ("HALT", &[0xFB, 0x76, 0x00]),
        // EI; and the STAT loop, disturbed by interrupts.
        (
            "interrupted",
            &[0xFB, 0xF0, 0x41, 0xE6, 3, 0xFE, 2, 0x20, 0xF8],
        ),
    ];
    for color in [false, true] {
        for (name, body) in programs {
            let name = format!("{name}, color {color}");
            compare(&name, waiting(body, color), waiting(body, color), 12);
            let mut console = waiting(body, color);
            for _ in 0..12 {
                console.run_frame(0, true);
            }
            let noted = console.work_ram()[..0x1000].iter().any(|&byte| byte != 0);
            assert!(noted, "{name} never got anywhere");
        }
    }
}

/// Waits for the start and the end of drawing by looking at a palette, video memory or
/// sprites, from every point of a line and at both speeds.
#[test]
fn waits_for_locked_memory_end_exactly_on_time() {
    // LDH A,(BCPD); LD A,($9000); LD A,($FE00). INC A tells ones from the rest.
    let reads: [&[u8]; 3] = [&[0xF0, 0x69], &[0xFA, 0, 0x90], &[0xFA, 0, 0xFE]];
    for (read, fast) in reads.iter().flat_map(|read| [(read, false), (read, true)]) {
        for (scroll, delay) in (0..8).flat_map(|s| (0..16).map(move |d| (s, d))) {
            // LD HL,$C000; LD A,scroll; LDH (SCX),A.
            let mut program = vec![0x21, 0, 0xC0, 0x3E, scroll, 0xE0, 0x43];
            if fast {
                program.extend([0x3E, 1, 0xE0, 0x4D, 0x10, 0]);
            }
            // Wait for line 145; XOR A; LDH (BCPS),A; LDH (BCPD),A; LD ($FE00),A.
            program.extend([0xF0, 0x44, 0xFE, 145, 0x20, 0xFA, 0xAF, 0xE0, 0x68]);
            program.extend([0xE0, 0x69, 0xEA, 0, 0xFE]);
            // Wait for line 10, and a little longer.
            program.extend([0xF0, 0x44, 0xFE, 10, 0x20, 0xFA]);
            program.extend(vec![0; delay]);
            for jump in [0x20, 0x28] {
                program.extend(*read);
                program.extend([0x3C, jump, 0xFD - read.len() as u8]);
            }
            // Note LY, STAT and DIV; JR to itself.
            program.extend([0xF0, 0x44, 0x22, 0xF0, 0x41, 0x22, 0xF0, 0x04, 0x22]);
            program.extend([0x18, 0xFE]);
            let [mut skipping, mut slow] =
                [(); 2].map(|()| console(0, 0, true, 0x8000, &[(START, &program)]));
            for _ in 0..4 {
                skipping.run_frame(0, true);
                run_frame_slowly(&mut slow, 0);
            }
            let name = format!("{read:x?}, fast {fast}, scroll {scroll}, delay {delay}");
            assert_eq!(slow.work_ram()[0], 10, "{name}");
            assert_eq!(skipping.work_ram()[..3], slow.work_ram()[..3], "{name}");
        }
    }
}

/// The same with a real game: `NOSTYRA_GB_GAME=<rom> cargo test -p nostyra-gb real_game`.
#[test]
fn a_real_game_runs_the_same_without_shortcuts() {
    let Some(path) = std::env::var_os("NOSTYRA_GB_GAME") else {
        eprintln!("skipped: NOSTYRA_GB_GAME is not set");
        return;
    };
    let rom = std::fs::read(path).unwrap();
    let [mut skipping, slow] = [(); 2].map(|()| Console::new(&Cartridge::parse(&rom).unwrap()));
    skipping.set_muted(true);
    compare("game", skipping, slow, 6000);
}
