//! How long frames are, what stops the processor, and what it finds on the bus.

use nostyra_core_kit::{Input, Machine, Memory};

use crate::cart2600::Scheme;
use crate::console2600::Console2600;
use crate::libretro_core::Console;
use crate::test_programs::{atari_7800, load, play, rom_2600, rom_7800, ALL};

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

/// Waits for the next line in other ways than with STA. $80 counts the lines of a frame.
#[test]
fn every_way_to_wait_for_a_line_waits_for_one() {
    for (wsync, name) in [(0x02, "x.a26"), (0x24, "x.a78")] {
        let turns = |wait: &[u8]| {
            let mut code = vec![0xA2, wsync]; // ldx #wsync
            code.extend(wait);
            code.extend([0xE6, 0x80, 0x4C, 0, 0xF0]); // inc 0x80, jmp 0xF000
            let is_7800 = wsync == 0x24;
            let rom = if is_7800 {
                rom_7800(&code, &[0x40])
            } else {
                rom_2600(&code)
            };
            let Some(mut console) = load(&rom, name) else {
                panic!("not loaded");
            };
            let mut count = || {
                play(&mut console, 1);
                let at = if is_7800 { 0x2080 } else { 0 };
                console.memory(Memory::Work)[at]
            };
            let before = count();
            count().wrapping_sub(before)
        };
        let usual = turns(&[0x85, wsync]);
        assert_eq!(u32::from(usual), if wsync == 2 { 320 } else { 263 } & 0xFF);
        for wait in [
            &[0x9A, 0x48][..], // txs, pha
            &[0x9A, 0x08],     // txs, php
            &[0xEE, wsync, 1], // inc 0x0100 + wsync
            &[0xE6, wsync],    // inc wsync
            &[0x95, 0],        // sta 0,x
        ] {
            assert_eq!(turns(wait), usual, "{name} {wait:X?}");
        }
    }
}

/// TIA leaves six bits of the bus alone: they show what was read before.
#[test]
fn reads_of_tia_show_what_was_on_the_bus() {
    for (code, left_over) in [
        (&[0xA5, 0x02][..], 0x02),            // lda 2
        (&[0xA2, 5, 0xB5, 0x02], 0x02),       // ldx #5, lda 2,x
        (&[0xA0, 5, 0xB6, 0x02, 0x8A], 0x02), // ldy #5, ldx 2,y, txa
        // ldx #0x2A, stx 0x90, ldx #0x72, lda 0x90,x: RAM is read, then address 2
        (&[0xA2, 0x2A, 0x86, 0x90, 0xA2, 0x72, 0xB5, 0x90], 0x2A),
        (&[0xAD, 0x02, 0x05], 0x05), // lda 0x502
        // ldx #1, txs, pla: the next opcode has been read, which is sta zp
        (&[0xA2, 1, 0x9A, 0x68], 0x05),
    ] {
        let mut code = code.to_vec();
        let end = 0xF000 + code.len() as u16 + 2;
        let [low, high] = end.to_le_bytes();
        code.extend([0x85, 0x80, 0x4C, low, high]); // sta 0x80, and stop there
        let mut console = Console2600::with_scheme(&rom_2600(&code), Scheme::Plain);
        console.run_frame(false);
        assert_eq!(console.bus.ram[0] & 0x3F, left_over, "{code:X?}");
    }
}

/// Reading can change a cartridge: a loop that does that must run every time.
#[test]
fn loops_that_only_read_still_switch_banks() {
    // 0xF000: bit 0xFFF0, jmp 0xF000. Each read brings the next bank.
    let bank = [&[0x2C, 0xF0, 0xFF, 0x4C, 0, 0xF0][..], &[0xEA; 0xFFA]].concat();
    let mut rom = bank.repeat(16);
    for bank in rom.as_chunks_mut::<0x1000>().0 {
        bank[0xFFA..].copy_from_slice(&[0, 0xF0, 0, 0xF0, 0, 0xF0]);
    }
    let banks = |every_loop: bool| {
        let mut console = Console2600::with_scheme(&rom, Scheme::Megaboy);
        console.bus.idle.off = every_loop;
        [(); 5].map(|()| {
            console.run_frame(false);
            console.bus.cart.banks[0]
        })
    };
    assert_eq!(banks(false), banks(true));
}

/// Sticks cannot lean to both sides.
#[test]
fn opposite_directions_cancel_each_other() {
    // lda SWCHA, sta 0x80, jmp 0xF000
    let code = [0xAD, 0x80, 0x02, 0x85, 0x80, 0x4C, 0, 0xF0];
    for (rom, name, at) in [
        (rom_2600(&code), "x.a26", 0),
        (rom_7800(&code, &[0x40]), "x.a78", 0x2080),
    ] {
        let Some(mut console) = load(&rom, name) else {
            panic!("not loaded");
        };
        for (up_down_left_right, expected) in [
            (0b0001, 0b1110),
            (0b0011, 0b1111),
            (0b1100, 0b1111),
            (0b1101, 0b1110),
            (0b1111, 0b1111),
            (0b1010, 0b0101),
        ] {
            let mut input = Input::NONE;
            input.pads[0] = up_down_left_right << 4;
            input.pads[1] = 1 << 4;
            console.step(&input, ALL);
            let port = console.memory(Memory::Work)[at];
            assert_eq!(port, expected << 4 | 0b1110, "{name}");
        }
    }
}
