//! Lines of the 2D units. The rows of sprites with mosaic were measured with programs that show
//! the same scenes.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use crate::console::Console;
use crate::memory::{OAM, PALETTES};
use crate::screen::{draw_line, Screen, View};
use crate::state_tests::{run, state, LOAD_ROM};
use crate::video::{SCREEN, WIDTH};
use crate::vram::Vram;

const WHITE: u32 = 0xFF_FFFF;
const EMPTY: [u32; WIDTH] = [0; WIDTH];

/// Bits of the first half of a sprite.
const MOSAIC: u16 = 1 << 12;
const TRANSLUCENT: u16 = 1 << 10;
const PICTURE: u16 = 3 << 10;
const COLORS: u16 = 1 << 13;

/// The first 2D unit with a memory for sprites and nothing else.
struct Bench {
    console: Console,
    screen: Screen,
}

/// The sprite's pictures (from 0 on), its place in the line, further bits, and its priority.
type Placed = (u16, u16, u16, u16);

impl Bench {
    fn new() -> Self {
        let mut console = Console::start(LOAD_ROM).unwrap();
        clear_sprites(&mut console);
        console.memory.set(PALETTES, 0x7FFF_u16.to_le_bytes());
        console.vram.control = [0; 9];
        console.vram.control[1] = 0x82;
        console.vram.arrange();
        for index in 0..256 {
            console
                .memory
                .set(PALETTES + 0x200 + 2 * index, (index as u16).to_le_bytes());
        }
        let mut bench = Self {
            console,
            screen: Screen::default(),
        };
        bench.screen.write(0, 0x1_1050, !0);
        bench
    }

    /// Four tiles that make 16 by 16 pixels: 0x10 to 0x1F from left to right for the first
    /// picture, 0x20 to 0x2F for the second, and so on, with holes.
    fn picture(&mut self, number: usize, holes: &[usize]) {
        for y in 0..16 {
            for x in (0..16).filter(|x| !holes.contains(x)) {
                let at = 0x400 * number + 64 * (y / 8 * 2 + x / 8) + 8 * (y % 8) + x % 8;
                let color = (16 * (number + 1) + x) as u8;
                self.console.memory.set(Vram::place(1, at as u32), [color]);
            }
        }
    }

    fn sprites(&mut self, sprites: &[Placed]) {
        for (index, &(picture, x, bits, priority)) in sprites.iter().enumerate() {
            let place = OAM + 8 * index;
            let last = (32 * picture) | (priority << 10);
            self.console
                .memory
                .set(place, (COLORS | bits | 20).to_le_bytes());
            self.console
                .memory
                .set(place + 2, (0x4000 | x).to_le_bytes());
            self.console.memory.set(place + 4, last.to_le_bytes());
        }
    }

    fn line(&mut self, line: usize, solid: &[u32; WIDTH]) -> [u32; WIDTH] {
        let console = &mut self.console;
        let view = View {
            unit: 0,
            memory: &console.memory,
            vram: &console.vram,
            solid,
        };
        draw_line(&self.screen, &view, line, &mut console.layers);
        console.layers.top.map(|color| color & 0x3F_3F3F)
    }

    /// The numbers of the colours from `x` on in base 16.
    fn row(&mut self, line: usize, x: usize, count: usize) -> String {
        let colors = self.line(line, &EMPTY);
        let names = colors[x..x + count].iter().map(|&color| {
            // The backdrop is white.
            match ((color & 63) / 2) | ((color >> 4) & 0x3E0) {
                0x3FF => "..".to_owned(),
                number => format!("{number:02x}"),
            }
        });
        names.collect::<Vec<_>>().join(" ")
    }
}

fn clear_sprites(console: &mut Console) {
    for index in 0..128 {
        console
            .memory
            .set(OAM + 8 * index, 0x0200_u16.to_le_bytes());
    }
}

/// Blocks of the mosaic begin at every fifth pixel of the screen here, whatever the sprite.
#[test]
fn sprites_with_mosaic_keep_to_their_blocks() {
    const M: u16 = MOSAIC;
    const MANY: &[usize] = &[2, 3, 4, 5, 9, 10];
    type Case = (&'static [&'static [usize]], &'static [Placed], &'static str);
    let cases: [Case; 8] = [
        // Blocks may also begin at a hole.
        (
            &[&[0, 1]],
            &[(0, 31, M, 0)],
            ".. .. .. .. .. 14 14 14 14 14 19 19 19 19 19 1e 1e .. .. ..",
        ),
        (
            &[&[], &[]],
            &[(0, 33, M, 0), (1, 49, M, 0)],
            ".. .. .. 10 10 12 12 12 12 12 17 17 17 17 17 1c 1c 1c 1c 1c 21 21 21 21 21 26",
        ),
        // A sprite above the one to its left starts a block.
        (
            &[&[], &[]],
            &[(0, 33, M, 1), (1, 41, M, 0)],
            ".. .. .. 10 10 12 12 12 12 12 17 20 20 20 20 24 24 24 24 24 29 29 29 29 29 2e 2e ..",
        ),
        (
            &[MANY, &[]],
            &[(0, 33, M, 0), (1, 33, M, 0)],
            ".. .. .. 10 10 22 22 22 22 22 17 17 17 17 17 1c 1c 1c 1c ..",
        ),
        (
            &[MANY, &[]],
            &[(0, 33, M, 0), (1, 33, 0, 0)],
            ".. .. .. 10 10 22 23 24 25 16 17 17 29 2a 1b 1c 1c 1c 1c ..",
        ),
        (
            &[&[3, 4], &[]],
            &[(0, 39, 0, 0), (1, 33, M, 0)],
            ".. .. .. 20 20 22 22 22 22 10 11 12 29 29 15 16 17 18 19 1a 1b 1c 1d 1e 1f ..",
        ),
        (
            &[MANY, &[]],
            &[(1, 33, M, 1), (0, 33, M, 0)],
            ".. .. .. 10 10 22 22 22 22 16 17 17 17 17 17 1c 1c 1c 1c ..",
        ),
        (
            &[MANY, &[2, 4, 10], &[]],
            &[(0, 33, M, 0), (1, 33, 0, 0), (2, 33, M, 0)],
            ".. .. .. 10 10 32 23 34 25 16 17 17 29 3a 3a 1c 1c 1c 1c ..",
        ),
    ];
    let mut wrong = Vec::new();
    for (pictures, sprites, expected) in cases {
        let mut bench = Bench::new();
        bench.screen.write(0x4C, 4 << 8, !0);
        for (number, holes) in pictures.iter().enumerate() {
            bench.picture(number, holes);
        }
        bench.sprites(sprites);
        let found = bench.row(20, 30, expected.len() / 3 + 1);
        if found != expected {
            wrong.push(format!("{sprites:?}\n  {found}\n  {expected}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The same from top to bottom, but nothing from outside the sprite.
#[test]
fn rows_of_the_mosaic_are_counted_from_the_top_of_the_screen() {
    let mut bench = Bench::new();
    bench.screen.write(0x4C, 7 << 12, !0);
    for y in 0..16 {
        let place = Vram::place(1, 128 * (y / 8) + 8 * (y % 8));
        bench.console.memory.set(place, [0x10 + y as u8]);
    }
    bench.sprites(&[(0, 0, MOSAIC, 0)]);
    let rows: Vec<_> = (19..37).map(|line| bench.row(line, 0, 1)).collect();
    let expected = ".. 10 10 10 10 14 14 14 14 14 14 14 14 1c 1c 1c 1c ..";
    assert_eq!(rows.join(" "), expected);
}

/// The 3D picture and pictures as sprites blend in their own way above a second target, also if
/// nothing shines through.
#[test]
fn brightness_leaves_what_blends_in_its_own_way() {
    const BRIGHTER: u32 = 2 << 6;
    const BELOW: u32 = 1 << 13;
    let mut bench = Bench::new();
    bench.screen.write(0, 0x1_0108, !0);
    bench.screen.write(0x54, 8, !0);
    let solid = [31 << 24 | 0x20; WIDTH];
    bench.screen.write(0x50, BRIGHTER | 1 | BELOW, !0);
    assert_eq!(bench.line(0, &solid)[0], 0x20);
    bench.screen.write(0x50, BRIGHTER | 1, !0);
    assert_eq!(bench.line(0, &solid)[0], 0x1F_1F2F);

    bench.screen.write(0, 0x1_1050, !0);
    let red = 0x8010_u16.to_le_bytes();
    bench.console.memory.set(Vram::place(1, 0), red);
    let place = OAM;
    bench.console.memory.set(place, PICTURE.to_le_bytes());
    bench.console.memory.set(place + 2, [0; 2]);
    bench
        .console
        .memory
        .set(place + 4, 0xF000_u16.to_le_bytes());
    bench.screen.write(0x50, BRIGHTER | 1 << 4 | BELOW, !0);
    assert_eq!(bench.line(0, &EMPTY)[0], 0x20);
    bench.screen.write(0x50, BRIGHTER | 1 << 4, !0);
    assert_eq!(bench.line(0, &EMPTY)[0], 0x1F_1F2F);
}

#[test]
fn the_3d_picture_is_blended_to_the_nearest_color() {
    let mut bench = Bench::new();
    bench.screen.write(0, 0x1_0108, !0);
    bench.screen.write(0x50, 1 << 13, !0);
    for alpha in 1..31 {
        let found = bench.line(0, &[alpha << 24 | 0x11_0B05; WIDTH])[0];
        let part = |front: u32| (front * (alpha + 1) + 62 * (31 - alpha) + 16) >> 5;
        let expected = part(0x11) << 16 | part(0x0B) << 8 | part(5);
        assert_eq!(found, expected, "alpha {alpha}");
    }
}

/// White that comes from a display switched off for a moment fades like a picture.
#[test]
fn a_blank_display_follows_the_brightness() {
    let mut console = Console::start(LOAD_ROM).unwrap();
    // The program has set up its screens by then.
    run(&mut console, 60, false);
    let mut show = |unit: usize, control: u32, brightness: u32| {
        for screen in &mut console.screens {
            screen.write(0, 0, !0);
            screen.write(0x6C, 0, !0);
        }
        console.screens[unit].write(0, control, !0);
        console.screens[unit].write(0x6C, brightness, !0);
        run(&mut console, 1, true);
        let is_below = (console.kept.power >> 15 & 1 != 0) != (unit == 0);
        console.picture[usize::from(is_below) * SCREEN * WIDTH + 100 * WIDTH] & WHITE
    };
    const BLACK: u32 = 2 << 14 | 16;
    for unit in 0..2 {
        assert_eq!(show(unit, 0x1_0080, 0), WHITE);
        assert_eq!(show(unit, 0x1_0080, BLACK), 0);
        assert_eq!(show(unit, 0x1_0080, 2 << 14 | 8), 0x82_8282);
        // Really off.
        assert_eq!(show(unit, 0, BLACK), WHITE);
    }
    // The second unit has no pictures from memory.
    assert_eq!(show(1, 0x2_0000, BLACK), WHITE);
    assert_eq!(show(1, 0x3_0000, BLACK), 0);
}

/// What one unit drew must not matter to the other, or a capture would depend on who looks.
#[test]
fn a_capture_of_a_mosaic_is_the_same_unseen() {
    let captured = |is_visible: bool| {
        let mut bench = Bench::new();
        bench.picture(0, &[2, 3, 4, 5, 9, 10]);
        bench.sprites(&[(0, 33, MOSAIC | TRANSLUCENT, 1)]);
        let mut console = bench.console;
        run(&mut console, 3, false);
        // The other unit: a sprite with the same note at the same place, and full tiles.
        console.vram.control[3] = 0x84;
        console.vram.control[0] = 0x80;
        console.vram.control[1] = 0x82;
        console.vram.arrange();
        for at in 0..0x400 {
            console.memory.set(Vram::place(3, at), [1]);
        }
        let first: [u8; 8] = console.memory.get(OAM);
        console.memory.set(OAM + 0x400, first);
        for screen in &mut console.screens {
            screen.write(0, 0x1_1050, !0);
            screen.write(0x4C, 4 << 8, !0);
        }
        console.screens[0].write(0x64, 1 << 31 | 3 << 20 | 16, !0);
        run(&mut console, 2, is_visible);
        let place = Vram::place(0, 2 * (20 * 256 + 32));
        let row: [u8; 40] = console.memory.get(place);
        assert_ne!(row, [0; 40]);
        state(&mut console)
    };
    assert!(captured(true) == captured(false));
}
