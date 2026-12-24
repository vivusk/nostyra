//! How long frames are, and what stops the processor.

use crate::cart2600::Scheme;
use crate::console2600::Console2600;
use crate::test_programs::{atari_7800, load, play, rom_2600, rom_7800};

/// Processor clocks that frames take, one after the other.
fn frame_clocks(code: &[u8]) -> Vec<i32> {
    let mut console = Console2600::with_scheme(&rom_2600(code), Scheme::Plain);
    let clocks = (0..5).map(|_| {
        console.run_frame(false);
        console.frame_clocks
    });
    clocks.collect()
}

/// The frame is over with the line in which the vertical sync began, whatever comes then.
#[test]
fn nothing_puts_off_the_end_of_a_frame() {
    // lda #2, sta VSYNC, 0xF004: sta RSYNC, jmp 0xF004
    let clocks = frame_clocks(&[0xA9, 2, 0x85, 0, 0x85, 3, 0x4C, 4, 0xF0]);
    assert!(
        clocks.iter().all(|&clocks| clocks <= 320 * 76),
        "{clocks:?}"
    );
    // Writes of VBLANK 38 clocks apart, so that some lie across the ends of lines.
    for shift in 0..38 {
        let mut code = vec![0xA9, 2, 0x85, 2, 0x85, 0]; // lda #2, sta WSYNC, sta VSYNC
        code.extend(vec![0xEA; shift / 2]);
        if shift % 2 == 1 {
            code.extend([0x24, 0x80]); // bit 0x80
        }
        let [low, high] = (0xF000 + code.len() as u16).to_le_bytes();
        code.extend([0x85, 1]); // sta VBLANK
        code.extend([0xEA; 16]);
        code.extend([0x4C, low, high]);
        let clocks = frame_clocks(&code);
        assert!(clocks[0] < 4 * 76, "shift {shift}: {clocks:?}");
    }
}

/// A program that sets CTRL and counts interrupts at $90. The first zone asks for one.
fn interrupts(control: u8) -> u8 {
    let code = [
        0xA9, 0x18, 0x85, 0x2C, 0xA9, 0, 0x85, 0x30, // the zones are at 0x1800
        0xA9, 0x8F, 0x8D, 0x00, 0x18, // lda #0x8F, sta 0x1800
        0xA9, control, 0x85, 0x3C, // lda #control, sta CTRL
        0x4C, 0x11, 0xF0, // 0xF011: jmp 0xF011
    ];
    let rom = rom_7800(&code, &[0xE6, 0x90, 0x40]); // inc 0x90, rti
    let Some(mut console) = load(&rom, "x.a78") else {
        panic!("not loaded");
    };
    play(&mut console, 3);
    let before = atari_7800(&mut console).bus.memory.read(0x2090);
    play(&mut console, 10);
    let after = atari_7800(&mut console).bus.memory.read(0x2090);
    after.wrapping_sub(before)
}

#[test]
fn there_are_no_interrupts_without_fetching() {
    assert_eq!(interrupts(0x40), 10);
    for control in [0x00, 0x20, 0x60] {
        assert_eq!(interrupts(control), 0, "CTRL {control:X}");
    }
}
