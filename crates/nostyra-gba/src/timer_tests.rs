//! Timers that change what they count.

use crate::test_programs::{console, STOP};

#[test]
fn a_timer_that_leaves_cascade_counts_from_then_on() {
    let mut m = console(b"", &[STOP]);
    // The first sample channel plays by timer 1.
    let clock = m.time.clock;
    m.write_io(0x84, 0x80, clock);
    m.write_io(0x82, 0x0604, clock);
    for _ in 0..4 {
        m.write_io32(0xA0, 0x7F80_7F80, clock);
    }
    m.write_io(0x106, 0x84, clock);
    for _ in 0..3 {
        m.run_frame(0, true);
    }
    let clock = m.time.clock;
    assert_eq!(m.read_timer(1, clock), 0);
    m.write_io(0x106, 0x80, clock);
    assert_eq!(m.read_timer(1, clock + 11), 10);
    m.audio().clear();
    m.run_frame(0, true);
    assert!(m.audio().len() < 2300, "{} samples", m.audio().len());
}
