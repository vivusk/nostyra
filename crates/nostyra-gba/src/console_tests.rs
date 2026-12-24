//! Switching on and starting again.

use crate::console::Console;
use crate::test_programs::{console, STOP};

/// Samples of a frame, left and right counted as one.
fn samples(m: &mut Console) -> usize {
    m.audio().clear();
    m.run_frame(0, true);
    m.audio().len() / 2
}

#[test]
fn a_start_in_mid_frame_plays_no_longer_than_it_takes() {
    let mut m = console(b"", &[STOP, 0xEF26_0000]); // SWI 0x26
    let first = samples(&mut m);
    let normal = samples(&mut m);
    assert!((1096..1099).contains(&normal), "{normal}");
    // The rest of the picture from line 126 on.
    assert!(first < normal / 3, "{first}");
    for _ in 0..200 {
        m.run_frame(0, true);
    }
    m.enter(0x0800_00C4);
    let after_call = samples(&mut m);
    assert!(after_call < normal / 3, "{after_call}");
    assert_eq!(m.pc(), 0x0800_00C0);
    m.audio().clear();
    m.reset();
    assert_eq!(samples(&mut m), first);
    assert_eq!(samples(&mut m), normal);
}
