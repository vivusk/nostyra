//! How long frames are, and what stops the processor.

use nostyra_core_kit::Machine;

use crate::cart2600::Scheme;
use crate::console2600::Console2600;
use crate::libretro_core::Console;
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

/// Three lines of vertical sync and 259 others, for ever.
fn picture(start: u16) -> Vec<u8> {
    let mut code = vec![0xA9, 2, 0x85, 2, 0x85, 0]; // lda #2, sta WSYNC, sta VSYNC
    code.extend([0x85, 2, 0x85, 2, 0x85, 2, 0xA9, 0, 0x85, 0]);
    code.extend([0xA2, 0, 0x85, 2, 0xCA, 0xD0, 0xFB]); // ldx #0, sta WSYNC, dex, bne
    code.extend([0x85, 2, 0x85, 2]);
    let [low, high] = start.to_le_bytes();
    code.extend([0x4C, low, high]);
    code
}

/// Some games take seconds before their first picture. That says nothing about the television.
#[test]
fn a_late_first_picture_is_not_for_pal() {
    let mut code = vec![0xA9, 8, 0x85, 0x80, 0xA2, 0, 0xA0, 0]; // lda #8, sta 0x80, ldx/ldy #0
    code.extend([0x88, 0xD0, 0xFD, 0xCA, 0xD0, 0xFA, 0xC6, 0x80, 0xD0, 0xF6]);
    code.extend(picture(0xF000 + code.len() as u16));
    // Twice the same bank, in a cartridge that does not say of what kind it is: only a picture
    // shows that it runs.
    let Some(mut console) = Console2600::new(&rom_2600(&code).repeat(2), None) else {
        panic!("not loaded");
    };
    assert!(!console.is_pal);
    assert_eq!(console.lines, 262);
    let late = (0..300).position(|_| {
        console.run_frame(false);
        console.synced
    });
    assert!(late > Some(60), "{late:?}");
}

/// What no television could show does not set the pace either.
#[test]
fn the_frame_rate_is_one_that_a_television_has() {
    let programs: [&[u8]; 3] = [
        // A sync in every other line.
        &[
            0xA9, 2, 0x85, 2, 0x85, 0, 0xA9, 0, 0x85, 2, 0x85, 0, 0x4C, 0, 0xF0,
        ],
        // Lines that start anew before they end.
        &[0xA9, 2, 0x85, 0, 0x85, 3, 0x4C, 4, 0xF0],
        // Nothing at all.
        &[0x4C, 0, 0xF0],
    ];
    for code in programs {
        for (name, usual) in [("x.a26", 60.0), ("x (Europe).a26", 50.0)] {
            let console = load(&rom_2600(code), name);
            let fps = Console::av_info(console.as_ref()).fps;
            assert!((fps - usual).abs() < 0.2, "{name} {code:X?}: {fps}");
        }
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
