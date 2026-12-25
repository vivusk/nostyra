//! The devices as programs reach them over their registers, right and wrong.

use crate::console::Console;
use crate::saves::DOMAIN;
use crate::state_tests::SMALL;

/// Bit 1 of the last byte asks the chip in the cartridge. This one is no 6105, and those only
/// turn all bits around.
#[test]
fn the_chip_in_the_cartridge_answers() {
    let mut console = Console::new(SMALL).unwrap();
    let question: [u8; 64] = std::array::from_fn(|n| if n == 63 { 2 } else { n as u8 });
    for (at, byte) in (0x1000..).zip(question) {
        console.ram.write8(at, byte);
    }
    for (to, register) in [(0x1000, 4), (0x2000, 1)] {
        console.write_si(0, to, 0);
        console.write_si(register, 0, 0);
        console.finish_si();
    }
    for (n, before) in (0..).zip(question) {
        let expected = match n {
            46 | 47 | 63 => 0,
            48.. => !before,
            _ => before,
        };
        assert_eq!(console.ram.read8(0x2000 + n), expected, "byte {n}");
    }
}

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
