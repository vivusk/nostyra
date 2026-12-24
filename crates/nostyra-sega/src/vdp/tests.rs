use super::*;

/// Fills `length` bytes from 0x1000 on with 0xAB and returns the first ones.
fn filled(length: u16, step: u16) -> Vec<u8> {
    let mut vdp = Vdp::new(false);
    let registers = [0x8114, 0x8F00 | step, 0x9300 | length, 0x9400, 0x9780];
    for command in registers.into_iter().chain([0x5000, 0x0080]) {
        vdp.write_control(command, 0);
    }
    vdp.write_data(0xABCD, 0);
    (0x1000..0x100C).map(|at| vdp.vram_byte(at)).collect()
}

/// The first word is written whole. The bytes after it each go to the other half of a word,
/// and the first of them already goes one step further.
#[test]
fn a_fill_goes_on_behind_its_first_word() {
    let (a, b) = (0xAB, 0xCD);
    assert_eq!(filled(1, 1), [a, b, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(filled(7, 1), [a, b, a, a, a, a, a, a, 0, 0, 0, 0]);
    assert_eq!(filled(4, 1), [a, b, a, a, 0, a, 0, 0, 0, 0, 0, 0]);
    assert_eq!(filled(3, 2), [a, b, 0, a, 0, a, 0, a, 0, 0, 0, 0]);
}
