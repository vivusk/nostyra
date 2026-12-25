//! The devices as programs reach them over their registers, right and wrong.

use crate::console::Console;
use crate::saves::DOMAIN;
use crate::state_tests::SMALL;

/// Damaged games ask for this.
#[test]
fn copies_behind_the_end_of_ram_do_nothing() {
    for (to, length) in [(0x90_0000, 0xFFF), (0xC0_0000, 0xFF), (0x7F_FFFE, 0xFF)] {
        for from in [0x1000_1000, 0x1000_1001, DOMAIN.start, 0x1FFF_FFF0] {
            for register in [2, 3] {
                let mut console = Console::new(SMALL).unwrap();
                console.write_pi(0, to, 0);
                console.write_pi(1, from, 0);
                console.write_pi(register, length, 0);
                assert!(console.pi.busy);
            }
        }
    }
}
