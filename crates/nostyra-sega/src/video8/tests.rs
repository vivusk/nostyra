//! When what a program writes is seen.

use super::*;

/// Tile 1 is a full square, and the topmost row of the background consists of it.
fn picture() -> Video8 {
    let mut video = Video8::new(System::Sms, false);
    for (register, value) in [(0, 4), (1, 0x40), (2, 0xFF), (5, 0xFF), (8, 0), (9, 0)] {
        command(&mut video, value, 0x80 | register, 0);
    }
    write(&mut video, 0x4000 | 0x20, &[0xFF, 0, 0, 0].repeat(8), 0);
    write(&mut video, 0x4000 | 0x3800, &[1, 0].repeat(32), 0);
    // No sprites.
    write(&mut video, 0x4000 | 0x3F00, &[0xD0], 0);
    write(&mut video, 0xC000, &[0, 0x3F], 0);
    video.line = 0;
    video
}

fn command(video: &mut Video8, low: u8, high: u8, since: i32) {
    video.write_control(low, since);
    video.write_control(high, since);
}

fn write(video: &mut Video8, address: u16, bytes: &[u8], since: i32) {
    let [low, high] = address.to_le_bytes();
    command(video, low, high, since);
    for &byte in bytes {
        video.write_data(byte, since);
    }
}

/// Goes through a whole frame; `act` may write while each line is under way.
fn frame(video: &mut Video8, act: impl Fn(&mut Video8, u16)) {
    for line in 0..video.lines_per_frame() {
        video.start_line(true);
        act(video, line);
        video.end_line();
    }
}

fn is_white(video: &Video8, line: usize) -> bool {
    video.pixels()[line * WIDTH + 20] == 0xFF_FFFF
}

#[test]
fn vertical_scrolling_is_taken_over_when_a_picture_starts() {
    let mut video = picture();
    let scroll_at = |at| {
        move |video: &mut Video8, line| {
            if line == at {
                command(video, 8, 0x89, 0);
            }
        }
    };
    frame(&mut video, scroll_at(2));
    assert!(is_white(&video, 7) && !is_white(&video, 8));
    command(&mut video, 0, 0x89, 0);
    // Below the picture is early enough for the next one.
    frame(&mut video, scroll_at(230));
    assert!(is_white(&video, 0));
    frame(&mut video, |_, _| {});
    assert!(!is_white(&video, 0));
}

#[test]
fn a_line_shows_what_was_written_before_it_began() {
    for (since, still_white) in [(10, false), (100, true)] {
        let mut video = picture();
        frame(&mut video, |video, line| {
            if line == 3 {
                write(video, 0xC001, &[0], since);
            }
        });
        assert!(is_white(&video, 2));
        assert_eq!(is_white(&video, 3), still_white);
        assert!(!is_white(&video, 4));
    }
}

#[test]
fn no_interrupt_comes_before_it_is_expected() {
    // The program changes the distance of the line interrupts in some line, also the last.
    for change in [3, 191, 192, 193, 260, 261] {
        let mut video = picture();
        command(&mut video, 0x14, 0x80, 0);
        command(&mut video, 16, 0x8A, 0);
        let expected = std::cell::Cell::new(0);
        for number in 0..3 {
            frame(&mut video, |video, line| {
                let now = number * video.lines_per_frame() + line;
                if video.line_done {
                    assert!(now >= expected.get(), "{now}, not {expected:?}");
                    video.line_done = false;
                    expected.set(0);
                }
                if line == change {
                    command(video, [100, 30][usize::from(number) % 2], 0x8A, 0);
                    expected.set(0);
                }
                expected.set(expected.get().max(now + video.lines_until_event()));
            });
        }
    }
}

#[test]
fn the_older_chip_knows_neither_mode_4_nor_line_interrupts() {
    let mut video = Video8::new(System::Sg1000, false);
    command(&mut video, 0xFC, 0x80, 0);
    command(&mut video, 0, 0x8A, 0);
    assert!(!video.mode4());
    frame(&mut video, |video, _| assert!(!video.irq()));
}

#[test]
fn a_picture_ends_once_whatever_its_height() {
    // 224 lines while line `up` is shown, 192 from line `down` on.
    for (up, down) in [(10, 200), (195, 230), (195, 220), (223, 10)] {
        let mut video = picture();
        command(&mut video, 6, 0x80, 0);
        let mut ends = Vec::new();
        for number in 0..4 {
            for line in 0..video.lines_per_frame() {
                video.start_line(true);
                if line == up {
                    command(&mut video, 0x50, 0x81, 0);
                }
                if line == down {
                    command(&mut video, 0x40, 0x81, 0);
                }
                video.end_line();
                if video.takes_picture() {
                    ends.push(number);
                }
            }
        }
        assert_eq!(ends, [0, 1, 2, 3], "{up} {down}");
    }
}
