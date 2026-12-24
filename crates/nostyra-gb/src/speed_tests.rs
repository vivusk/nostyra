//! What is under way while a Color changes its speed.

use crate::bus::{SERIAL_IRQ, TIMER_IRQ};
use crate::test_programs::{console, step, START};

/// Runs `before`, changes the speed (once more if `back`), and returns the clocks from the
/// end of the last change until `interrupt`.
fn clocks_until(interrupt: u8, before: &[u8], back: bool) -> u64 {
    // LD A,1; LDH (KEY1),A; STOP.
    let change = [0x3E, 1, 0xE0, 0x4D, 0x10, 0x00];
    let mut program = Vec::new();
    if back {
        program.extend(change);
    }
    program.extend(before);
    program.extend(change);
    // JR to itself.
    program.extend([0x18, 0xFE]);
    let mut console = console(0, 0, true, 0x8000, &[(START, &program)]);
    console.bus.frame_end = u64::MAX;
    let end = (START + program.len() - 2) as u16;
    while console.cpu.pc != end {
        step(&mut console);
    }
    let start = console.bus.clock;
    while console.bus.irq_flags & interrupt == 0 {
        step(&mut console);
        assert!(console.bus.clock < start + 1_000_000, "never came");
    }
    console.bus.clock - start
}

/// The divider starts from zero with the change, and stands still during the pause.
#[test]
fn the_timer_goes_on_at_the_new_speed() {
    // XOR A; LDH (TIMA),A; LDH (TMA),A; LD A,4; LDH (TAC),A: 256 steps of 1024.
    let timer = [0xAF, 0xE0, 5, 0xE0, 6, 0x3E, 4, 0xE0, 7];
    for (back, step) in [(false, 512), (true, 1024)] {
        let clocks = clocks_until(TIMER_IRQ, &timer, back);
        // Restarting the divider can count as one step.
        let steps = [255, 256].map(|steps| steps * step);
        let fits = steps.iter().any(|&right| clocks.abs_diff(right) < 32);
        assert!(fits, "back {back}: {clocks}");
    }
}

#[test]
fn a_transfer_goes_on_at_the_new_speed() {
    // LD A,$81; LDH (SC),A: 8 bits of 512, of which hardly anything is over before the change.
    let transfer = [0x3E, 0x81, 0xE0, 2];
    for (back, period) in [(false, 8 * 256), (true, 8 * 512)] {
        let clocks = clocks_until(SERIAL_IRQ, &transfer, back);
        assert!(clocks <= period, "back {back}: {clocks}");
        // Restarting the divider can cost up to one bit.
        assert!(clocks > period * 7 / 8 - 32, "back {back}: {clocks}");
    }
}
