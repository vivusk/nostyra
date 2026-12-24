//! How the machine as a whole keeps time, and what a reset leaves alone.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use crate::bus::CLOCK_RATE;
use crate::cartridge::Content;
use crate::console::{Console, FRAME};
use crate::test_programs::{console, state, store};
use crate::video::WIDTH;

const HANDLER: u16 = 0x0180;
/// Counts the display's frames.
const COUNTER: usize = 0x10;

/// A console with `rows` + 1 lines of `line` + 1 microseconds, whose program changes color 0
/// with every frame.
fn display(rows: u8, line: u8) -> Console {
    let mut program = vec![0x78];
    for (address, value) in [
        (0xFFF9, 0x08),
        (0xFD00, line),
        (0xFD01, 0x18),
        (0xFD08, rows),
        (0xFD09, 0x9F),
    ] {
        store(&mut program, address, value);
    }
    // CLI; BRA to itself.
    program.extend([0x58, 0x80, 0xFE]);
    // PHA; INC $10; LDA $10; STA BLUERED0; LDA #4; STA INTRST; PLA; RTI.
    let handler = [
        0x48, 0xE6, 0x10, 0xA5, 0x10, 0x8D, 0xB0, 0xFD, 0xA9, 0x04, 0x8D, 0x80, 0xFD, 0x68, 0x40,
    ];
    console(
        &program,
        &[(HANDLER, &handler), (0xFFFE, &HANDLER.to_le_bytes())],
    )
}

/// How many frames the game makes in ten seconds of the host's.
fn frames_in_ten_seconds(console: &mut Console, draw: bool) -> u32 {
    let mut frames = 0;
    let mut last = console.work_ram()[COUNTER];
    for _ in 0..10 * i64::from(CLOCK_RATE) / FRAME {
        console.run_frame(draw);
        let now = console.work_ram()[COUNTER];
        frames += u32::from(now.wrapping_sub(last));
        last = now;
    }
    frames
}

#[test]
fn games_run_at_their_own_speed() {
    // 60 Hz, 75 Hz and 50 Hz.
    for (rows, line, expected) in [(104, 158, 599), (104, 126, 750), (104, 189, 501)] {
        for draw in [true, false] {
            let frames = frames_in_ten_seconds(&mut display(rows, line), draw);
            assert!(frames.abs_diff(expected) <= 2, "{frames}, not {expected}");
        }
    }
}

#[test]
fn the_usual_display_is_shown_frame_by_frame() {
    // Also if it is a little faster or slower.
    for line in [158, 159] {
        let rows = if line == 158 { 104 } else { 103 };
        let mut console = display(rows, line);
        for _ in 0..10 {
            console.run_frame(true);
        }
        for frame in 0..600 {
            let before = console.pixels()[0];
            let counter = console.work_ram()[COUNTER];
            console.run_frame(true);
            assert_eq!(
                console.work_ram()[COUNTER],
                counter.wrapping_add(1),
                "{frame}"
            );
            assert_ne!(console.pixels()[0], before, "{line}, {frame}");
        }
    }
}

#[test]
fn sound_is_as_long_as_the_frames() {
    let mut console = display(104, 126);
    for _ in 0..600 {
        console.run_frame(true);
    }
    let expected = 600 * FRAME * 48_000 / i64::from(CLOCK_RATE);
    let samples = console.audio().len() as i64 / 2;
    assert!((samples - expected).abs() <= 2, "{samples}, not {expected}");
}

#[test]
fn a_reset_keeps_the_eeprom_and_the_memory_where_they_are() {
    let file = include_bytes!("../../../test-assets/roms/nostyra-test.lnx");
    let mut console = Console::new(Content::parse(file).unwrap());
    let start = console.work_ram().as_ptr();
    let cells = console.battery_ram().as_ptr();
    console.battery_ram()[..2].copy_from_slice(&[1, 2]);
    let show = |console: &mut Console| {
        for _ in 0..30 {
            console.run_frame(true);
        }
        console.pixels().to_vec()
    };
    let first = show(&mut console);
    console.reset();
    assert_eq!(console.work_ram().as_ptr(), start);
    assert_eq!(console.battery_ram().as_ptr(), cells);
    assert_eq!(console.battery_ram()[..3], [1, 2, 0xFF]);
    assert!(show(&mut console) == first);
}

#[test]
fn a_reset_is_like_switching_on() {
    let file = include_bytes!("../../../test-assets/roms/nostyra-test.lnx");
    let [mut fresh, mut used] = [(); 2].map(|()| Console::new(Content::parse(file).unwrap()));
    for _ in 0..200 {
        used.hold_buttons(3, 1);
        used.run_frame(true);
    }
    // In the middle of a command to the EEPROM: a start bit came, and the clock is high.
    let chip = used.bus.eeprom.as_mut().unwrap();
    for counter in [0, 0x80, 0x82] {
        chip.set_lines(counter, true);
    }
    fresh.battery_ram().copy_from_slice(used.battery_ram());
    used.reset();
    used.hold_buttons(0, 0);
    assert!(state(&mut used) == state(&mut fresh));
}

#[test]
fn the_picture_goes_on_at_the_start_of_the_memory() {
    for address in (0xFF00..=0xFFFFu16).step_by(4) {
        let mut console = display(104, 158);
        for (at, byte) in console.work_ram()[..0x100].iter_mut().enumerate() {
            *byte = at as u8 ^ 0x5A;
        }
        console.bus.video.address = address;
        for _ in 0..4 {
            console.run_frame(true);
        }
        // The line that crosses the end, or the one that begins there.
        let line = usize::from(address.wrapping_neg()) / (WIDTH / 2);
        let first = address.wrapping_add((line * (WIDTH / 2)) as u16);
        for (i, &pens) in console.bus.video.frame()[line].pens.iter().enumerate() {
            let at = usize::from(first.wrapping_add(i as u16));
            // The program writes there in the meantime.
            if at != COUNTER {
                assert_eq!(pens, console.bus.ram[at], "{address:X}, {at:X}");
            }
        }
    }
}
