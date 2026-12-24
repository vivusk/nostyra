//! The copy against the program's own reads, and machines with it against one without.

use nostyra_core_kit::SavedState;

use super::{RegisterCopy, REGISTERS};
use crate::console::Console;
use crate::random_program_tests::machines;
use crate::test_programs::{console, state, write};

const SEEDS: u32 = 60;
const FRAMES: u32 = 10;

/// What the memory map shows.
fn shown(console: &mut Console) -> RegisterCopy {
    let mut copy = [0; REGISTERS + 1];
    console.memory_map(&mut |start, block| match start {
        0xFF00 => copy[..REGISTERS].copy_from_slice(block),
        0xFFFF => copy[REGISTERS] = block[0],
        _ => {}
    });
    copy
}

/// What the program reads now. From the last register to the first, which is not how the copy
/// is made: a read must not depend on the others.
fn read_by_program(console: &mut Console) -> RegisterCopy {
    let clock = console.bus.clock;
    let mut copy = [0; REGISTERS + 1];
    copy[REGISTERS] = console.bus.read(0xFFFF, clock);
    for register in (0..REGISTERS).rev() {
        copy[register] = console.bus.read(0xFF00 + register as u16, clock);
    }
    copy
}

fn buttons(frame: u32) -> u8 {
    [0, 0xFF, 0x12, 0][frame as usize % 4]
}

/// Runs a test for many random programs on both consoles.
fn for_random_programs(test: fn([Console; 3], &str)) {
    std::thread::scope(|scope| {
        for color in [false, true] {
            scope.spawn(move || {
                for seed in 0..SEEDS {
                    test(
                        machines(seed, color),
                        &format!("seed {seed}, color {color}"),
                    );
                }
            });
        }
    });
}

#[test]
fn the_copy_is_what_the_program_reads() {
    for_random_programs(|[mut usual, mut other, _], place| {
        for frame in 0..FRAMES {
            usual.run_frame(buttons(frame), true);
            let found = shown(&mut usual);
            // Another machine does the reading, so that this one runs on untouched.
            assert!(other.load_state(&state(&mut usual)));
            assert_eq!(shown(&mut other), found, "{place}, frame {frame}, loaded");
            let expected = read_by_program(&mut other);
            assert_eq!(found, expected, "{place}, frame {frame}");
        }
        usual.reset();
        let found = shown(&mut usual);
        assert_eq!(found, read_by_program(&mut usual), "{place}, reset");
    });
}

#[test]
fn nobody_can_tell_that_a_copy_was_made() {
    for_random_programs(|[mut with, mut without, _], place| {
        for frame in 0..FRAMES {
            let render = frame % 3 != 0;
            with.run_frame(buttons(frame), render);
            without.play_frame(buttons(frame), render);
            without.registers.fill(0xA5);
            assert_eq!(with.bus.next_event, without.bus.next_event, "{place}");
            assert_eq!(with.bus.steady_until, without.bus.steady_until, "{place}");
            assert!(with.picture() == without.picture(), "{place}, {frame}");
            assert!(with.audio() == without.audio(), "{place}, {frame}: sound");
            // Saving settles some things by itself, so not after every frame.
            if frame % 2 == 1 {
                let same = state(&mut with) == state(&mut without);
                assert!(same, "{place}, {frame}: state");
            }
        }
    });
}

#[test]
fn the_copy_follows_a_loaded_state_at_once() {
    let mut c = console(0x1B, 3, true, 0x2_0000, &[]);
    write(&mut c, 0x42, 0x5A);
    write(&mut c, 0xFF, 0x04);
    c.run_frame(0, true);
    let (before, saved) = (shown(&mut c), state(&mut c));
    assert_eq!((before[0x42], before[REGISTERS]), (0x5A, 0x04));
    write(&mut c, 0x42, 0x11);
    write(&mut c, 0xFF, 0x00);
    c.run_frame(0x01, true);
    let later = shown(&mut c);
    assert_eq!((later[0x42], later[REGISTERS]), (0x11, 0x00));
    assert!(c.load_state(&saved));
    assert_eq!(shown(&mut c), before);
}

/// A copy unit can hold the clock up after the frame's last event, so that the timer, the link
/// port and their interrupts have not been looked at yet.
#[test]
fn what_is_due_stays_due() {
    let machine = || {
        let mut c = console(0, 0, true, 0x8000, &[]);
        c.run_frame(0, true);
        // The timer at full speed, about to overflow; a fast transfer.
        for (register, value) in [(0x06, 0x12), (0x05, 0xF0), (0x07, 5), (0x02, 0x83)] {
            write(&mut c, register, value);
        }
        c.bus.clock += 1000;
        c.bus.sound.finish(c.bus.clock);
        c
    };
    let (mut with, mut without) = (machine(), machine());
    let due = with.bus.next_event;
    assert!(due < with.bus.clock);
    with.copy_registers();
    assert_eq!(shown(&mut with), read_by_program(&mut machine()));
    assert_eq!(with.registers[0x0F] & 0x0C, 0x0C, "both interrupts show");
    assert_eq!(with.bus.next_event, due);
    assert_eq!(with.bus.irq_flags, without.bus.irq_flags);
    assert!(state(&mut with) == state(&mut without));
}
