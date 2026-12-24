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

/// Counts pictures and frame interrupts in 10 frames, with the height changed at two lines.
fn pictures_and_interrupts(changes: [(u16, u16); 2]) -> (usize, usize) {
    let mut vdp = Vdp::new(false);
    vdp.write_control(0x8174, 0);
    let (mut pictures, mut interrupts) = (0, 0);
    let mut now = 0;
    for _ in 0..10 * 262 {
        now += LINE;
        while let Some(end) = vdp.catch_up_within_picture(now) {
            pictures += 1;
            vdp.rebase(end);
            now -= end;
            vdp.catch_up(0);
        }
        for (line, command) in changes {
            if vdp.line == line {
                vdp.write_control(command, now);
            }
        }
        if vdp.interrupt_level() == 6 {
            vdp.interrupt_taken(6);
            interrupts += 1;
        }
    }
    (pictures, interrupts)
}

/// 240 lines and back again is how programs open the borders. The picture ends once per
/// frame all the same, as in Genesis Plus GX.
#[test]
fn every_frame_ends_once_whatever_its_height() {
    let still = (0xFFFF, 0);
    assert_eq!(pictures_and_interrupts([still; 2]), (10, 10));
    for changes in [
        [(200, 0x817C), (230, 0x8174)],
        [(226, 0x817C), (100, 0x8174)],
        [(223, 0x817C), (0, 0x8174)],
    ] {
        let found = pictures_and_interrupts(changes);
        assert_eq!(found, (10, 10), "{changes:?}");
    }
}

/// Saved values that contradict each other must not leave the picture or stop the clock.
#[test]
fn a_damaged_state_draws_only_lines_there_are_and_ends_every_picture() {
    for (step, line) in [
        (Step::Draw, 250),
        (Step::Draw, 239),
        (Step::FrameInterrupt, 3),
        (Step::Start, 230),
    ] {
        let mut damaged = Vdp::new(false);
        (damaged.step, damaged.line) = (step, line);
        damaged.next_step = damaged.line_start + 999;
        let mut bytes = vec![0; 0x1_1000];
        damaged.sync(&mut StateCodec::save(&mut bytes, 0, 1), 0);
        let mut vdp = Vdp::new(false);
        vdp.sync(&mut StateCodec::load(&bytes, 0, 1), 0);
        assert_eq!(vdp.next_step, vdp.time_of_step());
        for _ in 0..3 {
            let end = vdp.catch_up_within_picture(263 * LINE);
            assert!(end.is_some(), "line {line}");
            vdp.rebase(end.unwrap());
            vdp.catch_up(0);
        }
    }
}

/// Runs one frame of 262 lines.
fn frame(vdp: &mut Vdp) {
    vdp.catch_up(262 * LINE);
    vdp.rebase(262 * LINE);
}

#[test]
fn a_still_picture_follows_every_register() {
    // Mode 5, 40 columns; a tile of colour 1 everywhere, which is white.
    let mut vdp = Vdp::new(false);
    for command in [0x8004, 0x8144, 0x8C81, 0x8F02, 0x4000, 0] {
        vdp.write_control(command, 0);
    }
    for _ in 0..16 {
        vdp.write_data(0x1111, 0);
    }
    for command in [0xC002, 0] {
        vdp.write_control(command, 0);
    }
    vdp.write_data(0x0EEE, 0);
    let left = |vdp: &Vdp| [vdp.pixels()[320 * 100], vdp.pixels()[320 * 100 + 8]];
    for _ in 0..2 {
        frame(&mut vdp);
    }
    assert_eq!(left(&vdp), [0xFF_FFFF; 2]);
    // The first column blank and back.
    for (command, expected) in [(0x8024, 0), (0x8004, 0xFF_FFFF)] {
        vdp.write_control(command, 0);
        frame(&mut vdp);
        frame(&mut vdp);
        assert_eq!(left(&vdp), [expected, 0xFF_FFFF]);
    }
}

#[test]
fn a_hidden_frame_draws_the_lines_it_has_of_the_next_picture() {
    let mut vdp = Vdp::new(false);
    for command in [0x8004, 0x8144, 0x8C81, 0x8F02] {
        vdp.write_control(command, 0);
    }
    let end = vdp.catch_up_within_picture(262 * LINE).unwrap();
    vdp.rebase(end);
    // The backdrop turns white; a long copy takes a hidden frame to line 50 of the next one.
    for command in [0xC000, 0] {
        vdp.write_control(command, 0);
    }
    vdp.write_data(0x0EEE, 0);
    vdp.drawing = false;
    vdp.catch_up((262 + 38 + 50) * LINE);
    let line = |line: usize| vdp.pixels()[WIDTH * line];
    assert_eq!([line(49), line(100)], [0xFF_FFFF, 0]);
}
