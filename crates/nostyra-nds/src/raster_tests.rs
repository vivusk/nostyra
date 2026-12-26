//! Single polygons on the screen. What is expected was measured with the test programs of the
//! review, or follows from the console's own way of going from line to line.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use crate::console::Console;
use crate::gx_light::Light;
use crate::gx_matrix::Matrix;
use crate::raster_span::divide;
use crate::state_tests::{run, LOAD_ROM};
use crate::video::{SCREEN, WIDTH};
use crate::vram::Vram;

/// Bits of DISP3DCNT.
const TEXTURES: u32 = 1;
const BLENDS: u32 = 1 << 3;
const SMOOTH: u32 = 1 << 4;
const EDGES: u32 = 1 << 5;

const SOLID: u32 = 31 << 16 | 1 << 24;
const RED: u32 = 0x3F;
const BLUE: u32 = 0x3F_0000;

/// A console whose 3D hardware is told what to draw by the test.
struct Bench(Console);

/// X, Y in pixels, and S, T in 16ths of a texel. Y is exact for multiples of 3.
type Corner = [i32; 4];

impl Bench {
    fn new(control: u32) -> Self {
        let mut console = Console::start(LOAD_ROM).unwrap();
        run(&mut console, 3, false);
        console.gx.swaps = false;
        console.gx.vblank(0);
        for table in 0x330 / 4..0x3C0 / 4 {
            console.raster.registers.write(4 * table, 0, !0);
        }
        console.raster.registers.write(0x354, 0x7FFF, !0);
        console.raster.registers.write(0x350, 31 << 16, !0);
        console.raster.registers.write(0x060, control, !0);
        // Bank A for textures, E for their palettes.
        for bank in [1, 2, 3, 5, 6] {
            console.vram.control[bank] = 0;
        }
        (console.vram.control[0], console.vram.control[4]) = (0x83, 0x83);
        console.vram.arrange();
        console.memory.bytes[Vram::place(0, 0)..][..0x2_0000].fill(0);
        console.raster.forget();
        let mut bench = Self(console);
        for mode in 0..4 {
            bench.run(0x10, &[mode]);
            bench.run(0x15, &[]);
        }
        bench.run(0x60, &[0xBFFF_0000]);
        bench.run(0x29, &[SOLID | 3 << 6]);
        bench.run(0x2A, &[0]);
        bench.color(0x7FFF);
        bench
    }

    fn run(&mut self, command: u8, given: &[u32]) {
        let mut all = [0; 32];
        all[..given.len()].copy_from_slice(given);
        self.0.gx.run(command, &all);
    }

    fn color(&mut self, color: u32) {
        self.run(0x20, &[color]);
    }

    fn attributes(&mut self, value: u32) {
        self.run(0x29, &[value | 3 << 6]);
    }

    fn polygon(&mut self, z: i32, corners: &[Corner]) {
        self.run(0x40, &[u32::from(corners.len() == 4)]);
        for &[x, y, s, t] in corners {
            self.run(0x22, &[s as u32 & 0xFFFF | (t as u32) << 16]);
            let (x, y) = (32 * x - 4096, 4096 - y * 128 / 3);
            self.run(
                0x23,
                &[x as u32 & 0xFFFF | (y as u32) << 16, z as u32 & 0xFFFF],
            );
        }
    }

    fn rectangle(&mut self, z: i32, [left, top, right, bottom]: [i32; 4]) {
        let corners = [[left, top], [left, bottom], [right, bottom], [right, top]];
        self.polygon(z, &corners.map(|[x, y]| [x, y, 0, 0]));
    }

    fn show(&mut self) {
        self.show_with(1);
    }

    /// `flags` as for SWAP_BUFFERS.
    fn show_with(&mut self, flags: u32) {
        self.run(0x50, &[flags]);
        self.0.gx.vblank(0);
        let console = &mut self.0;
        console
            .raster
            .render(console.gx.finished(), &mut console.memory, &console.vram);
    }

    fn at(&self, x: usize, y: usize) -> u32 {
        self.0.raster.line(y)[x]
    }

    /// A picture of 256 by 256 whose texels say where they are.
    fn map(&mut self) {
        let first = Vram::place(0, 0);
        for at in 0..0x1_0000 {
            let (s, t) = (at & 0xFF, at >> 8);
            let texel = s | (t & 127) << 8 | 0x8000;
            let bytes = (texel as u16).to_le_bytes();
            self.0.memory.bytes[first + 2 * at..][..2].copy_from_slice(&bytes);
        }
        self.0.raster.forget();
        self.run(0x2A, &[5 << 20 | 5 << 23 | 7 << 26 | 3 << 16]);
    }
}

/// S, and T modulo 128, of a texel of the map.
fn place(color: u32) -> [usize; 2] {
    let [red, green, blue] = [0, 8, 16].map(|at| (color >> at & 63) as usize / 2);
    let texel = red | green << 5 | blue << 10;
    [texel & 0xFF, texel >> 8]
}

/// In 2D made of 3D polygons every texel counts, whatever the size: also in both directions.
#[test]
fn every_texel_goes_to_its_own_pixel() {
    let mut wrong = Vec::new();
    for size in (3..=189).step_by(6) {
        let mut bench = Bench::new(TEXTURES);
        bench.map();
        let end = 16 * size;
        let corners = [
            [0, 0, 0, 0],
            [0, size, 0, end],
            [size, size, end, end],
            [size, 0, end, 0],
        ];
        bench.polygon(0, &corners);
        bench.show();
        for y in 0..size as usize {
            for x in 0..size as usize {
                if place(bench.at(x, y)) != [x, y % 128] {
                    wrong.push((size, x, y));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} texels {:?}", wrong.len(), &wrong[..4]);
}

/// Where a side goes further to the side than down, its values follow the pixels.
#[test]
fn texels_keep_their_place_along_flat_sides() {
    // The four kinds of flat side, left and right, and a steep one.
    let shapes: [[[i32; 2]; 4]; 5] = [
        [[20, 30], [120, 60], [180, 60], [180, 30]],
        [[120, 30], [20, 60], [180, 60], [180, 30]],
        [[60, 30], [160, 60], [20, 60], [20, 30]],
        [[160, 30], [60, 60], [20, 60], [20, 30]],
        [[50, 30], [20, 90], [180, 90], [180, 30]],
    ];
    for (n, shape) in shapes.into_iter().enumerate() {
        // Marked borders are drawn in full; with the number of the rear plane they stay as
        // they are.
        let mut bench = Bench::new(TEXTURES | EDGES);
        bench.map();
        bench.attributes(31 << 16);
        bench.polygon(0, &shape.map(|[x, y]| [x, y, 16 * x + 8, 16 * y + 8]));
        bench.show();
        for y in 31..59 {
            for x in (0..WIDTH).filter(|&x| bench.at(x, y) != 31 << 24) {
                let [s, t] = place(bench.at(x, y));
                assert!(
                    s.abs_diff(x) <= 1 && t.abs_diff(y) <= 1,
                    "{n} {x} {y}: {s} {t}"
                );
            }
        }
    }
}

/// First and last pixel of a line.
fn extent(bench: &Bench, y: usize) -> [usize; 2] {
    let mut seen = (0..WIDTH).filter(|&x| bench.at(x, y) & 0xFF_FFFF != 0);
    let first = seen.next().unwrap();
    [first, seen.next_back().unwrap_or(first)]
}

/// The console rounds the slope down to 18 fraction bits and goes through the middle of the
/// pixels of flat sides. Without smooth or marked borders some are left to the neighbour.
#[test]
fn flat_sides_cover_the_pixels_of_the_console() {
    // [x, y, width, height], to the right or to the left.
    for [x, y, width, height] in [[10, 6, 172, 39], [31, 60, 97, 33], [5, 3, 200, 87]] {
        for is_right_side in [false, true] {
            for goes_right in [false, true] {
                for is_solid in [false, true] {
                    let mut bench = Bench::new(BLENDS);
                    let alpha = if is_solid { 31 } else { 20 };
                    bench.attributes(1 << 24 | alpha << 16);
                    let (from, to) = if goes_right {
                        (x, x + width)
                    } else {
                        (x + width, x)
                    };
                    let other = if is_right_side { 0 } else { 255 };
                    let end = y + height;
                    let corners = [[from, y], [to, end], [other, end], [other, y]];
                    bench.polygon(0, &corners.map(|[x, y]| [x, y, 0, 0]));
                    bench.show();
                    for line in 1..height - 1 {
                        let step = width * ((1 << 18) / height);
                        let after = |lines: i32| {
                            let way = step * lines;
                            let way = if goes_right { way } else { -way };
                            ((from << 18) + way + (1 << 17)) >> 18
                        };
                        let [low, high] = [
                            after(line).min(after(line + 1)),
                            after(line).max(after(line + 1)),
                        ];
                        let wanted = match (is_right_side, goes_right, is_solid) {
                            (false, true, true) => high,
                            (false, ..) => low,
                            (true, false, true) => low - 1,
                            (true, ..) => high - 1,
                        };
                        let seen = extent(&bench, (y + line) as usize);
                        assert_eq!(
                            seen[usize::from(is_right_side)] as i32,
                            wanted,
                            "{width}x{height} line {line} {is_right_side} {goes_right} {is_solid}"
                        );
                    }
                }
            }
        }
    }
}

/// Measured with melonDS DS: light of any direction, white, on a white shining surface.
#[test]
fn shine_depends_on_the_angle_as_on_the_console() {
    const NORMALS: [[i32; 3]; 7] = [
        [0, 0, 509],
        [194, 0, 470],
        [423, 0, 283],
        [492, 0, 131],
        [509, 0, 16],
        [-210, 0, -464],
        [-423, 0, -283],
    ];
    let measured = [
        ([0, 0, -509], [28, 20, 0, 0, 0, 0, 0]),
        ([-441, 0, -254], [14, 27, 17, 0, 0, 0, 0]),
        ([-501, 0, 88], [0, 16, 27, 17, 6, 0, 0]),
        ([-441, 0, 254], [0, 0, 28, 24, 15, 9, 0]),
        ([-254, 0, 441], [0, 0, 0, 26, 23, 0, 21]),
        ([-88, 0, 501], [0, 0, 0, 0, 8, 0, 2]),
    ];
    let mut same = [0; 16];
    (0..4).for_each(|i| same[5 * i] = 4096);
    let same = Matrix(same);
    for (direction, brightness) in measured {
        let mut light = Light::default();
        let packed = direction
            .iter()
            .rev()
            .fold(0, |all, &part: &i32| all << 10 | part as u32 & 0x3FF);
        light.set_direction(packed, &same);
        light.set_color(0x7FFF);
        light.set_specular(0x7FFF);
        let seen = NORMALS.map(|normal| light.shade(normal, &same, 1)[0]);
        assert_eq!(seen, brightness, "{direction:?}");
    }
}

/// "Decal" puts a texture on the colour of the corners. Without one only that colour is left.
#[test]
fn decals_without_a_texture_have_the_colour_of_the_corners() {
    for control in [TEXTURES, 0] {
        let mut bench = Bench::new(control);
        bench.attributes(SOLID | 1 << 4);
        // If textures are switched off it does not matter that there is one.
        bench.run(0x2A, &[if control == 0 { 7 << 26 } else { 0 }]);
        bench.color(31);
        bench.rectangle(0, [30, 30, 60, 60]);
        bench.show();
        assert_eq!(bench.at(40, 40), 31 << 24 | RED);
    }
}

#[test]
fn polygons_beyond_the_right_border_are_not_seen() {
    for control in [0, SMOOTH, EDGES, SMOOTH | EDGES] {
        let mut bench = Bench::new(control);
        // Polygons outside are dropped before, but not those that touch the border.
        bench.polygon(0, &[[256, 9, 0, 0], [256, 99, 0, 0], [290, 99, 0, 0]]);
        bench.polygon(0, &[[256, 120, 0, 0], [256, 150, 0, 0], [256, 150, 0, 0]]);
        bench.show();
        for y in 0..SCREEN {
            assert_eq!(bench.at(255, y), 31 << 24, "{control:x} {y}");
        }
    }
}

/// A texture with alpha does not make a polygon translucent as far as its borders matter.
#[test]
fn textures_with_alpha_have_borders_like_others() {
    for format in [1, 6] {
        let mut bench = Bench::new(TEXTURES | BLENDS | EDGES);
        // Everything has colour 0 of a palette and full alpha.
        let first = Vram::place(0, 0);
        let texel = if format == 1 { 7 << 5 } else { 31 << 3 };
        bench.0.memory.bytes[first..][..64].fill(texel);
        let palette = Vram::place(4, 0);
        bench.0.memory.bytes[palette..][..2].copy_from_slice(&0x7FFF_u16.to_le_bytes());
        bench.0.raster.forget();
        // All edges are blue.
        for pair in 0..4 {
            let colors = 31 << 10 | 31 << 26;
            bench.0.raster.registers.write(0x330 + 4 * pair, colors, !0);
        }
        bench.run(0x2A, &[format << 26 | 3 << 16]);
        bench.rectangle(0, [30, 30, 60, 60]);
        bench.show();
        assert_eq!(bench.at(40, 40) & 0xFF_FFFF, 0x3F_3F3F, "{format}");
        assert_eq!(bench.at(30, 40) & 0xFF_FFFF, BLUE, "{format}");
        assert_eq!(bench.at(40, 59) & 0xFF_FFFF, BLUE, "{format}");
    }
}

/// 48 textures of 4 MiB each: more than there may be at a time, and still all are right.
#[test]
fn a_picture_with_too_many_textures_needs_no_more_memory() {
    let mut bench = Bench::new(TEXTURES);
    let first = Vram::place(0, 0);
    // Each begins 8 bytes further on, in colours that count them.
    for (n, bytes) in bench.0.memory.bytes[first..][..0x400]
        .as_chunks_mut::<8>()
        .0
        .iter_mut()
        .enumerate()
    {
        let texel = (0x8001 | n as u16).to_le_bytes();
        bytes.as_chunks_mut::<2>().0.fill(texel);
    }
    bench.0.raster.forget();
    for n in 0..48 {
        bench.run(0x2A, &[7 << 26 | 7 << 23 | 7 << 20 | n as u32]);
        let [x, y] = [n % 8 * 30, n / 8 * 30];
        bench.rectangle(0, [x, y, x + 30, y + 30]);
    }
    bench.show();
    for n in 0..48 {
        let color = bench.at(n % 8 * 30 + 15, n / 8 * 30 + 15);
        assert_eq!(place(color), [n | 1, 0], "{n}");
    }
    assert!(bench.0.raster.texel_count() <= 9 << 20);
}

/// Without blending a translucent polygon gives its colour, but no pixel gets thinner. The
/// shadows of karts on their way over the 2D picture count on it.
#[test]
fn without_blending_the_higher_alpha_stays() {
    let mut bench = Bench::new(0);
    let translucent = |alpha: u32| alpha << 16 | 1 << 24;
    bench.0.raster.registers.write(0x350, 0, !0);
    bench.color(0x1F);
    bench.rectangle(0, [30, 30, 60, 60]);
    bench.color(0x7C00);
    bench.attributes(translucent(10));
    bench.rectangle(-300, [45, 30, 90, 60]);
    bench.show();
    assert_eq!(bench.at(40, 40), 31 << 24 | RED);
    assert_eq!(bench.at(50, 40), 31 << 24 | BLUE);
    assert_eq!(bench.at(70, 40), 10 << 24 | BLUE);
}

/// As a damaged state may have it. The numbers must not overflow, which the tests check only
/// without `--release`.
#[test]
fn a_polygon_may_say_that_it_goes_on_below_its_corners() {
    let mut bench = Bench::new(0);
    let corners = [[100, 30], [40, 60], [60, 99], [100, 69]];
    bench.polygon(0, &corners.map(|[x, y]| [x, y, 0, 0]));
    bench.show();
    let console = &mut bench.0;
    // So that it is drawn again.
    console.gx.lists.serial += 1;
    for list in &mut console.gx.lists.lists {
        list.polygons[0].bottom = 192;
        for (i, vertex) in list.vertices[..4].iter_mut().enumerate() {
            vertex.w = 0x7000 + i as u32;
        }
    }
    console
        .raster
        .render(console.gx.finished(), &mut console.memory, &console.vram);
    assert_ne!(bench.at(80, 60) >> 24, 0);
}

/// Games draw ropes and rays as triangles with two equal corners.
#[test]
fn polygons_that_are_only_a_line_are_seen_whole() {
    let ends = [
        [[30, 30], [90, 60]],
        [[90, 30], [30, 60]],
        [[30, 30], [60, 60]],
        [[60, 30], [30, 60]],
        [[30, 30], [45, 90]],
        [[45, 30], [30, 90]],
    ];
    for control in [0, EDGES, SMOOTH, SMOOTH | EDGES] {
        for [a, b] in ends {
            for corners in [vec![a, b, b], vec![a, b, b, a]] {
                let mut bench = Bench::new(control);
                let white = 0x7FFF_7FFF;
                bench.0.raster.registers.write(0x330, white, !0);
                let corners: Vec<Corner> = corners.iter().map(|&[x, y]| [x, y, 0, 0]).collect();
                bench.polygon(0, &corners);
                bench.show();
                let shown = |x: usize, y: usize| bench.at(x, y) & 0xFF_FFFF != 0;
                let [width, height] = [0, 1].map(|i| (a[i] - b[i]).unsigned_abs() as usize);
                // A pixel in every column or in every line, whichever are more.
                let seen = if width > height {
                    (30..90).filter(|&x| (30..60).any(|y| shown(x, y))).count()
                } else {
                    (30..90).filter(|&y| (30..90).any(|x| shown(x, y))).count()
                };
                let all = width.max(height);
                // A smooth border can cover nothing of some pixels, as on the console.
                let least = if control == SMOOTH { all * 3 / 4 } else { all };
                assert!(
                    (least..=all).contains(&seen),
                    "{control:X} {a:?} {b:?}: {seen}"
                );
            }
        }
    }
}

/// Where both sides of a sliver go through the same pixels.
#[test]
fn slivers_cover_the_pixels_of_the_console() {
    const TO_THE_LEFT: [[i32; 2]; 3] = [[84, 30], [60, 39], [63, 39]];
    const TO_THE_RIGHT: [[i32; 2]; 3] = [[60, 30], [84, 39], [87, 39]];
    // A line, and its first and last pixel without borders of any kind.
    let slivers = [
        // Leftwards the left side belongs to it whole.
        (TO_THE_LEFT, 30, [81, 83]),
        (TO_THE_LEFT, 33, [73, 75]),
        // Rightwards only what the left side leaves of the right one.
        (TO_THE_RIGHT, 31, [65, 65]),
        (TO_THE_RIGHT, 34, [73, 74]),
        // The last line above a level lower side is there whole.
        (TO_THE_LEFT, 38, [60, 64]),
        (TO_THE_RIGHT, 38, [81, 86]),
    ];
    for (corners, line, wanted) in slivers {
        let mut bench = Bench::new(0);
        bench.polygon(0, &corners.map(|[x, y]| [x, y, 0, 0]));
        bench.show();
        assert_eq!(extent(&bench, line), wanted, "{corners:?}, line {line}");
    }
}

/// How much of its pixels a sliver covers, as the console shows it. Where both sides go
/// through a pixel, the left one counts.
#[test]
fn smooth_slivers_are_covered_as_on_the_console() {
    let mut bench = Bench::new(SMOOTH);
    let corners = [[84, 30], [60, 39], [63, 39]];
    bench.polygon(0, &corners.map(|[x, y]| [x, y, 0, 0]));
    bench.show();
    let lines = [
        (33, 73, vec![2, 26, 51, 41]),
        (35, 68, vec![10, 35, 59, 51]),
        (36, 65, vec![2, 26, 51, 41, 12]),
    ];
    for (y, first, wanted) in lines {
        let seen = (first..first + wanted.len()).map(|x| bench.at(x, y) & 0x3F);
        let seen: Vec<u32> = seen.collect();
        // Read off a picture with 8 bits per colour.
        let is_near = |(a, b): (&u32, &u32)| a.abs_diff(*b) <= 1;
        assert!(seen.iter().zip(&wanted).all(is_near), "line {y}: {seen:?}");
    }
}

/// Translucent polygons have all of their borders as soon as any of the effects is on.
#[test]
fn translucent_polygons_keep_their_borders_with_every_effect() {
    let extents = |control: u32| {
        let mut bench = Bench::new(control);
        bench.attributes(16 << 16 | 1 << 24);
        bench.polygon(0, &[[60, 30, 0, 0], [84, 39, 0, 0], [40, 60, 0, 0]]);
        bench.show();
        let empty = bench.at(0, 0);
        let drawn = |y: usize| {
            let mut line = (0..WIDTH).filter(|&x| bench.at(x, y) != empty);
            (line.next(), line.next_back())
        };
        (30..60).map(drawn).collect::<Vec<_>>()
    };
    let whole = extents(BLENDS);
    assert_ne!(whole, extents(0));
    for control in [SMOOTH, EDGES, SMOOTH | EDGES, BLENDS | SMOOTH] {
        assert_eq!(whole, extents(control), "{control:X}");
    }
}

#[test]
fn there_is_no_shadow_without_a_mask() {
    const SHADOW: u32 = 3 << 4 | 15 << 16;
    let wall = [30, 30, 90, 60];
    for has_mask in [false, true] {
        let mut bench = Bench::new(BLENDS);
        bench.color(0x1F);
        bench.rectangle(0, wall);
        bench.color(0);
        if has_mask {
            // Its number is 0, and a part of it lies behind the wall.
            bench.attributes(SHADOW);
            bench.rectangle(300, [30, 30, 60, 60]);
        }
        bench.attributes(SHADOW | 2 << 24);
        bench.rectangle(-300, wall);
        bench.show();
        assert_eq!(bench.at(40, 40) == 31 << 24 | RED, !has_mask);
        assert_eq!(bench.at(75, 40), 31 << 24 | RED);
    }
}

/// The console sorts polygons by their last line, and these shadows end above their masks.
#[test]
fn a_shadow_that_is_sorted_before_its_mask_is_seen() {
    const SHADOW: u32 = 3 << 4 | 15 << 16;
    let mut bench = Bench::new(BLENDS);
    bench.color(0x1F);
    bench.rectangle(0, [30, 30, 90, 150]);
    bench.color(0);
    for top in [30, 90] {
        bench.attributes(SHADOW);
        bench.rectangle(300, [30, top, 60, top + 30]);
        bench.attributes(SHADOW | 2 << 24);
        bench.rectangle(-300, [30, top, 90, top + 15]);
    }
    bench.show_with(0);
    const LIT: u32 = 31 << 24 | RED;
    for top in [30, 90] {
        assert_ne!(bench.at(40, top + 10), LIT, "{top}");
        assert_eq!(bench.at(75, top + 10), LIT, "{top}");
        assert_eq!(bench.at(40, top + 20), LIT, "{top}");
    }
}

#[test]
fn dividing_with_the_table_is_exact() {
    for length in 1..512 {
        let is_right = |value: i32| divide(value, length) == value.div_euclid(length as i32);
        // Around every multiple, where a wrong rounding shows first.
        let most = (1 << 25) / length as i32;
        for times in (0..=most).step_by(1 + most as usize / 4000).chain([most]) {
            let value = times * length as i32;
            for value in [value - 1, value, value + 1] {
                assert!(is_right(value) && is_right(-value), "{value} / {length}");
            }
        }
    }
}
