//! Calls of the BIOS from programs.

use crate::test_programs::{console, set, word, STOP};

#[test]
fn a_game_that_plays_by_the_sound_driver_goes_on() {
    let mut code = vec![0xE3A0_4402]; // MOV R4,#0x2000000
    for number in (0x1A..=0x1E).chain(0x20..=0x24).chain(0x28..=0x2A) {
        code.extend([0xE1A0_0004, 0xEF00_0000 | number << 16]); // MOV R0,R4; SWI
    }
    for entry in 0..36 {
        // LDR R1,[R4,#n]; MOV LR,PC; BX R1
        code.extend([0xE594_1000 | 4 * entry, 0xE1A0_E00F, 0xE12F_FF11]);
    }
    code.extend(set(0, 0x600D));
    code.extend([0xE584_0100, STOP]); // STR R0,[R4,#0x100]
    let mut m = console(b"", &code);
    m.run_frame(0, true);
    assert_eq!(word(&mut m, 0x100), 0x600D);
    // Nothing behind the 36 pointers was touched.
    assert_eq!(word(&mut m, 0x90), 0);
}
