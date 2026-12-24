//! Video modes, and pictures that nobody wants to see.

use nostyra_core_kit::{Input, Machine, Outputs};

use crate::console::Console;
use crate::test_programs::{for_each_seed, noisy_console, state, stir, Random};

/// A console with a video mode as in GP1(08h), and the usual display ranges.
fn console(mode: u32) -> Console {
    let mut console = Console::new(false);
    console.has_own_bios = false;
    let is_pal = mode & 8 != 0;
    let lines = if is_pal {
        0x13 | 0x133 << 10
    } else {
        0x10 | 0x100 << 10
    };
    for control in [
        0x0800_0000 | mode,
        0x0300_0000,
        0x0500_0000,
        0x0600_0000 | 0x260 | (0x260 + 2560) << 12,
        0x0700_0000 | lines,
    ] {
        console.write_gpu_control(control, console.clock);
    }
    console
}

fn picture(console: &mut Console) -> (usize, usize, Vec<u32>) {
    let outputs = Outputs {
        video: true,
        audio: false,
    };
    console.step(&Input::NONE, outputs);
    let picture = console.picture();
    (picture.width, picture.height, picture.pixels.to_vec())
}

#[test]
fn all_video_modes_have_their_sizes() {
    let widths = [(0, 256), (1, 320), (2, 512), (3, 640), (0x40, 368)];
    for (mode, width) in widths {
        for (pal, lines) in [(0, 240), (8, 288)] {
            for (tall, height) in [(0, lines), (0x24, lines * 2), (0x20, lines), (4, lines)] {
                let mode = mode | pal | tall;
                let (w, h, pixels) = picture(&mut console(mode));
                assert_eq!((w, h), (width, height), "mode {mode:#x}");
                assert_eq!(pixels.len(), w * h);
            }
        }
    }
}

#[test]
fn colours_have_15_or_24_bits() {
    let mut console = console(1);
    let words = [0xA000_0000, 0, 1 << 16 | 4, 0x0201_7C1F, 0x0605_0403];
    console.write_gpu(words, 0);
    let (_, _, pixels) = picture(&mut console);
    assert_eq!(pixels[..2], [widened(0x7C1F), widened(0x0201)]);
    console.write_gpu_control(0x0800_0011, console.clock);
    let (_, _, pixels) = picture(&mut console);
    // Bytes 1F 7C 01, 02 03 04.
    assert_eq!(pixels[..2], [0x001F_7C01, 0x0002_0304]);
}

fn widened(color: u32) -> u32 {
    let channel = |shift: u32| {
        let value = color >> shift & 31;
        value << 3 | value >> 2
    };
    channel(0) << 16 | channel(5) << 8 | channel(10)
}

/// With interlace, only lines of the half picture that is not on display change.
#[test]
fn interlace_protects_the_lines_on_display() {
    let mut console = console(0x27);
    console.run_frame();
    console.write_gpu([0xE100_0000, 0x0200_00FF, 0, 16 << 16 | 16], console.clock);
    let drawn = |console: &Console, line: usize| console.vram()[line * 1024] != 0;
    let odd = usize::from(console.gpu.draws_odd_lines);
    assert!(drawn(&console, odd) && !drawn(&console, 1 - odd));
    // Unless the program allows it.
    console.write_gpu([0xE100_0400, 0x0200_00FF, 0, 16 << 16 | 16], console.clock);
    assert!(drawn(&console, 0) && drawn(&console, 1));
}

#[test]
fn skipped_and_muted_frames_do_not_change_the_state() {
    for_each_seed(|seed| {
        let mut all = noisy_console(seed);
        let mut other = noisy_console(seed);
        let mut random = Random(seed);
        for frame in 0..6 {
            for (console, wanted) in [(&mut all, 3), (&mut other, random.below(4))] {
                stir(console, &mut Random(seed + frame));
                let outputs = Outputs {
                    video: wanted & 1 != 0,
                    audio: wanted & 2 != 0,
                };
                console.step(&Input::NONE, outputs);
            }
            assert!(
                state(&mut all) == state(&mut other),
                "seed {seed}, frame {frame}"
            );
        }
        let (all, other) = (picture(&mut all), picture(&mut other));
        assert!(all == other, "seed {seed}: pictures");
    });
}

/// `gpu/texture-flip` of ps1-tests on a real console: a rectangle that is flipped in x
/// starts at the odd one of its first two texels.
#[test]
fn flipped_rectangles_start_at_an_odd_texel() {
    let mut console = console(1);
    let texture = [0xA000_0000, 256 << 16 | 512, 1 << 16 | 64];
    let pixels = (0..32).map(|i| (0x101 + 2 * i) << 16 | (0x100 + 2 * i));
    console.write_gpu(texture.into_iter().chain(pixels), 0);
    for (flips, first, expected) in [
        (0, 16, [0x110, 0x111, 0x112]),
        (1 << 12, 16, [0x111, 0x110, 0x10F]),
        (1 << 12, 17, [0x111, 0x110, 0x10F]),
    ] {
        let page = 0xE100_0000 | flips | 2 << 7 | 1 << 4 | 8;
        let rectangle = [0x6500_0000, 0, first, 1 << 16 | 3];
        console.write_gpu([0xE300_0000, 0xE407_FFFF, page], 0);
        console.write_gpu(rectangle, 0);
        assert_eq!(console.vram()[..3], expected, "{flips:x} {first}");
    }
}
