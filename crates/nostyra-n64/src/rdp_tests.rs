//! Small things that games depend on without anybody noticing. The numbers were read off
//! pictures that Mupen64Plus-Next drew with its exact RDP.

use crate::memory::Ram;
use crate::rdp_pipeline::Pipeline;

const WIDTH: u64 = 32;
const IMAGE: u32 = 0x1000;
const TEXTURE: u32 = 0x8000;
/// What is in the picture before.
const BEHIND: u32 = 0x1020_3000;

const SHADE: Combine = [[15, 15, 31, 4], [7, 7, 7, 4]];
const TEXTURE_0: Combine = [[15, 15, 31, 1], [7, 7, 7, 1]];
const TEXTURE_1: Combine = [[15, 15, 31, 2], [7, 7, 7, 2]];
const LOD_FRACTION: Combine = [[6, 15, 13, 7], [7, 7, 7, 6]];
const COMBINED: Combine = [[15, 15, 31, 0], [7, 7, 7, 0]];
const NO_DITHER: u64 = 15 << 36;
const TWO_CYCLES: u64 = 1 << 52;

/// a, b, c and d, for colours and alpha.
type Combine = [[u64; 4]; 2];
type Values = [f64; 4];

struct Paper {
    pipeline: Pipeline,
    ram: Ram,
}

impl Paper {
    fn new() -> Self {
        let mut paper = Self {
            pipeline: Pipeline::new(),
            ram: Ram::new(),
        };
        for at in 0..WIDTH as u32 {
            paper.ram.write32(IMAGE + at * 4, BEHIND);
        }
        paper.send(&[
            0x3F << 56 | 3 << 51 | (WIDTH - 1) << 32 | u64::from(IMAGE),
            0x2D << 56 | WIDTH << 14 | 1 << 2,
        ]);
        paper
    }

    fn send(&mut self, commands: &[u64]) {
        for command in commands {
            self.pipeline.command(&[*command], &mut self.ram);
        }
    }

    fn combine(&mut self, [first, second]: [Combine; 2]) {
        let [[a, b, c, d], [e, f, g, h]] = first;
        let [[a1, b1, c1, d1], [e1, f1, g1, h1]] = second;
        let high = a << 20 | c << 15 | e << 12 | g << 9 | a1 << 5 | c1;
        let low = b << 28 | b1 << 24 | e1 << 21 | g1 << 18 | d << 15 | f << 12 | h << 9;
        self.send(&[0x3C << 56 | high << 32 | low | d1 << 6 | f1 << 3 | h1]);
    }

    /// One line as a triangle: values at the left, and per pixel.
    fn line(&mut self, shade: [Values; 2], texture: [Values; 2], level: u64) -> Vec<[u8; 3]> {
        let mut words = vec![
            0x0E << 56 | 1 << 55 | level << 51 | 4 << 32 | 4 << 16,
            WIDTH << 48,
            0,
            WIDTH << 48,
        ];
        for values in [shade, texture] {
            let [start, step] = values.map(|values| values.map(|v| (v * 65536.0).round() as i32));
            let high = |v: [i32; 4]| {
                v.iter()
                    .fold(0, |all, v| all << 16 | (*v as u32 >> 16) as u64)
            };
            let low = |v: [i32; 4]| v.iter().fold(0, |all, v| all << 16 | u64::from(*v as u16));
            words.extend([high(start), high(step), low(start), low(step), 0, 0, 0, 0]);
        }
        self.pipeline.command(&words, &mut self.ram);
        (0..WIDTH as u32)
            .map(|x| {
                let [r, g, b, _] = self.ram.read32(IMAGE + x * 4).to_be_bytes();
                [r, g, b]
            })
            .collect()
    }

    fn reds(&mut self, shade: [Values; 2], texture: [Values; 2], level: u64) -> Vec<u8> {
        let line = self.line(shade, texture, level);
        line.into_iter().map(|[red, ..]| red).collect()
    }
}

const NOTHING: [Values; 2] = [[0.0; 4]; 2];

/// The start of a line loses ten bits, a step five.
#[test]
fn slopes_lose_their_lowest_bits() {
    let part = |n: i32| f64::from(n) / 65536.0;
    let mut paper = Paper::new();
    paper.send(&[0x2F << 56 | NO_DITHER]);
    paper.combine([SHADE; 2]);
    // With all bits, the next number would come at pixels 10 and 4.
    let start = 8.0 - part(200);
    let shade = [[start; 4], [8.0 + part(20), 8.0 + part(50), 8.0, 0.0]];
    for (x, [red, green, _]) in paper.line(shade, NOTHING, 0).into_iter().enumerate() {
        let expected = (x * 8 + 7) as u8;
        assert_eq!((red, green), (expected, expected), "pixel {x}");
    }
}

/// Fog-like mixes: 255 is one for the alpha of the pixel, but not for the other two.
#[test]
fn an_opaque_pixel_hides_what_is_behind_it() {
    let force = 0x4040;
    for (a, expected) in [(0, 200), (2, 194)] {
        let mut paper = Paper::new();
        paper.send(&[0x2F << 56 | NO_DITHER | a << 26 | 1 << 22 | force]);
        paper.combine([SHADE; 2]);
        let shade = [[200.0, 100.0, 50.0, 255.0], [0.0; 4]];
        assert_eq!(paper.reds(shade, NOTHING, 0)[8], expected);
    }
}

/// The coverage that is in the picture has three bits, and alpha keeps no more next to it.
#[test]
fn alpha_and_coverage_mix_in_steps() {
    let mut paper = Paper::new();
    paper.send(&[0x2F << 56 | NO_DITHER | 1 << 22 | 1 << 18 | 0x4040]);
    paper.combine([SHADE; 2]);
    let shade = [[200.0, 100.0, 50.0, 1.8], [0.0, 0.0, 0.0, 8.2]];
    let line = paper.reds(shade, NOTHING, 0);
    assert_eq!(line[..12], [2, 2, 2, 2, 27, 27, 27, 27, 52, 52, 52, 52]);
}

#[test]
fn a_key_keeps_what_is_close_to_its_center() {
    let mut paper = Paper::new();
    let (width, center, scale) = (0x40, 0x80, 0x10);
    paper.send(&[
        0x2A << 56 | width << 44 | width << 32 | center << 24 | scale << 16 | center << 8 | scale,
        0x2B << 56 | width << 16 | center << 8 | scale,
        0x38 << 56 | 0xFFFF_FFFF,
        // The colour of the fog by the alpha of the key.
        0x2F << 56 | 1 << 40 | NO_DITHER | 3 << 30 | 1 << 22 | 0x4040,
    ]);
    paper.combine([[[4, 6, 6, 7], [7, 7, 7, 6]]; 2]);
    let shade = [[0.0; 4], [8.2; 4]];
    let line = paper.reds(shade, NOTHING, 0);
    assert_eq!(line[5..12], [16, 16, 30, 150, 255, 255, 255]);
    assert_eq!(line[19..25], [255, 255, 195, 75, 16, 16]);

    // The colour is the one that was compared.
    paper.send(&[0x2F << 56 | 1 << 40 | NO_DITHER]);
    assert_eq!(paper.reds(shade, NOTHING, 0)[..4], [0, 8, 16, 24]);
}

/// Eight tiles of one colour each: the smallest is a quarter of the largest.
fn sizes() -> Paper {
    let mut paper = Paper::new();
    for n in 0..8u32 {
        for at in 0..8 {
            let colour = (n + 1) << 11;
            paper
                .ram
                .write32(TEXTURE + n * 32 + at * 4, colour << 16 | colour);
        }
    }
    paper.send(&[
        0x3D << 56 | 2 << 51 | u64::from(TEXTURE),
        0x35 << 56 | 2 << 51 | 7 << 24,
        0x33 << 56 | 7 << 24 | 127 << 12,
    ]);
    for n in 0..8 {
        let mask = 2 << 14 | 2 << 4;
        paper.send(&[0x35 << 56 | 2 << 51 | 1 << 41 | (n * 4) << 32 | n << 24 | mask]);
    }
    paper
}

#[test]
fn far_pixels_take_smaller_textures() {
    let (lod, sharpen, detail) = (1 << 48, 1 << 49, 1 << 50);
    let perspective = 1 << 51;
    let filter = 3 << 42;
    let texture = [
        [0.0, 0.0, f64::from(0x7000), 0.0],
        [40.0, 20.0, -820.0, 0.0],
    ];
    let line = |mode: u64, combine: Combine| {
        let mut paper = sizes();
        paper.send(&[0x2F << 56 | TWO_CYCLES | lod | perspective | filter | NO_DITHER | mode]);
        paper.combine([combine, COMBINED]);
        paper.reds(NOTHING, texture, 2)
    };
    // The numbers of the tiles.
    let tiles = |mode, combine| -> Vec<u8> {
        let line = line(mode, combine);
        line.into_iter()
            .step_by(4)
            .map(|red| (red >> 3) - 1)
            .collect()
    };
    assert_eq!(tiles(detail, TEXTURE_0), [1, 1, 2, 2, 3, 3, 3, 3]);
    assert_eq!(tiles(0, TEXTURE_0), [0, 0, 1, 1, 2, 2, 2, 2]);
    assert_eq!(tiles(sharpen, TEXTURE_1), [1, 1, 2, 2, 2, 2, 2, 2]);

    let fraction = line(detail, LOD_FRACTION);
    // The divider of the console gives a little less here and there.
    let expected = [
        120, 136, 176, 192, 224, 4, 20, 40, 64, 88, 116, 152, 184, 232, 10, 40,
    ];
    for (x, (own, expected)) in fraction.iter().zip(expected).enumerate() {
        assert!(
            own.abs_diff(expected) <= 4,
            "pixel {x}: {own}, not {expected}"
        );
    }
    assert_eq!(line(0, LOD_FRACTION)[14..], [255; 18]);
}

#[test]
fn dark_colours_get_brighter_with_gamma() {
    let measured = [(0, 0), (1, 16), (2, 22), (3, 26), (120, 174), (255, 254)];
    for (from, to) in measured {
        assert_eq!(crate::vi::GAMMA[from], to);
    }
}

/// U and V are there for two pixels at once, and may be negative.
#[test]
fn yuv_goes_through_the_filter() {
    let mut paper = Paper::new();
    let rows: [[u32; 8]; 2] = [
        [0xC3C4_ADC4, 0xA546_A5E0, 0x4CE0_5332, 0, 0, 0, 0, 0],
        [0x3C7A_C0D0, 0xBB9F_9D4F, 0x736B_8CC4, 0, 0, 0, 0, 0],
    ];
    for (n, word) in rows.as_flattened().iter().enumerate() {
        paper.ram.write32(TEXTURE + n as u32 * 4, *word);
    }
    paper.send(&[
        0x3D << 56 | 1 << 53 | 2 << 51 | 15 << 32 | u64::from(TEXTURE),
        0x35 << 56 | 1 << 53 | 2 << 51 | 2 << 41 | 7 << 24,
        0x34 << 56 | 7 << 24 | 15 << 14 | 1 << 2,
        0x35 << 56 | 1 << 53 | 2 << 51 | 2 << 41 | 1 << 14 | 4 << 4,
        0x2C << 56
            | 175 << 45
            | (-43i64 as u64 & 511) << 36
            | (-89i64 as u64 & 511) << 27
            | 222 << 18,
    ]);
    // 9 + 3 * 11.1 is ten 32nds into the second row; here rows are counted from there.
    let texture = [[5.0, 10.0, 0.0, 0.0], [13.3, 0.0, 0.0, 0.0]];
    let bilinear = 1 << 45;
    let mut line = |mode: u64| {
        paper.send(&[0x2F << 56 | bilinear | NO_DITHER | mode]);
        paper.combine([TEXTURE_0; 2]);
        paper.line(NOTHING, texture, 0)
    };
    let plain = line(3 << 42);
    assert_eq!(
        plain[..4],
        [[23, 50, 173], [16, 49, 173], [11, 47, 197], [4, 45, 153]]
    );
    let converted = line(0);
    let expected = [
        [255, 143, 255],
        [255, 143, 255],
        [255, 155, 255],
        [236, 156, 255],
    ];
    assert_eq!(converted[..4], expected);
}

/// Inputs that are not there must not be what the last triangle left behind: a loaded state
/// knows nothing of that.
#[test]
fn inputs_that_are_not_there_are_the_same_every_time() {
    // Not what the triangle before has read.
    const NOW: u32 = 0x4050_6000;
    let memory = NO_DITHER | 3 << 26 | 1 << 22 | 2 << 18 | 0x4000;
    // An alpha of 0 takes all coverage away, and the colour goes only where that overflows.
    let hidden = NO_DITHER | 1 << 22 | 0x1080;
    let cases = [
        (NO_DITHER, [TEXTURE_0; 2], 0),
        (NO_DITHER, [COMBINED; 2], 0),
        (NO_DITHER | TWO_CYCLES, [COMBINED; 2], 0),
        // Without the setting that reads the picture, its colours are there all the same.
        (memory, [SHADE; 2], NOW >> 8),
        (hidden, [SHADE; 2], NOW >> 8),
    ];
    for (n, (modes, combine, expected)) in cases.into_iter().enumerate() {
        let mut paper = Paper::new();
        for at in 0..64 {
            paper.ram.write32(TEXTURE + at * 4, 0xFFEE_DDCC);
        }
        paper.send(&[
            0x3D << 56 | 3 << 51 | 31 << 32 | u64::from(TEXTURE),
            0x35 << 56 | 3 << 51 | 8 << 41,
            0x34 << 56 | 28 << 12,
            0x2F << 56 | NO_DITHER | TWO_CYCLES | 0x40,
        ]);
        paper.combine([TEXTURE_0, COMBINED]);
        paper.line([[99.0; 4], [0.0; 4]], [[0.0; 4], [32.0, 0.0, 0.0, 0.0]], 0);
        for at in 0..WIDTH as u32 {
            paper.ram.write32(IMAGE + at * 4, NOW);
        }
        paper.send(&[0x2F << 56 | modes]);
        paper.combine(combine);
        // A rectangle has neither texture nor shade.
        paper.send(&[0x36 << 56 | (WIDTH * 4) << 44 | 4 << 32]);
        for x in 0..WIDTH as u32 {
            let colour = paper.ram.read32(IMAGE + x * 4) >> 8;
            assert_eq!(colour, expected, "case {n}, pixel {x}");
        }
    }
}

/// With two cycles, the alpha of the first one is compared.
#[test]
fn the_first_of_two_cycles_decides_if_a_pixel_is_drawn() {
    const PRIMITIVE_ALPHA: Combine = [[15, 15, 31, 4], [7, 7, 7, 3]];
    for (first, drawn) in [(200, true), (100, false)] {
        let mut paper = Paper::new();
        let (primitive, shade) = if drawn {
            (first, 100.0)
        } else {
            (first, 200.0)
        };
        paper.send(&[
            0x2F << 56 | NO_DITHER | TWO_CYCLES | 3 << 26 | 2 << 18 | 1,
            0x39 << 56 | 128,
            0x3A << 56 | primitive,
        ]);
        paper.combine([PRIMITIVE_ALPHA, SHADE]);
        let line = paper.reds([[77.0, 0.0, 0.0, shade], [0.0; 4]], NOTHING, 0);
        assert_eq!(line[8], if drawn { 77 } else { (BEHIND >> 24) as u8 });
    }
}

/// The two coordinates change places, and take their steps along.
#[test]
fn a_flipped_rectangle_keeps_the_steps_of_its_coordinates() {
    let mut paper = Paper::new();
    for at in 0..0x400 {
        let (x, y) = (at % 32, at / 32);
        paper.ram.write32(TEXTURE + at * 4, x << 24 | y << 16);
    }
    paper.send(&[
        0x3D << 56 | 3 << 51 | 31 << 32 | u64::from(TEXTURE),
        0x35 << 56 | 3 << 51 | 8 << 41,
        0x34 << 56 | (15 * 4) << 12 | (15 * 4),
        0x2F << 56 | NO_DITHER | 3 << 42,
    ]);
    paper.combine([TEXTURE_0; 2]);
    let command = 0x25 << 56 | (16 * 4) << 44 | 4 << 32;
    // Half a texel of the second one per pixel.
    paper.pipeline.command(&[command, 0x0200], &mut paper.ram);
    for x in 0..16 {
        let colour = paper.ram.read32(IMAGE + x * 4) >> 16;
        assert_eq!(colour, x / 2, "pixel {x}");
    }
}

const PRIMITIVE: Combine = [[15, 15, 31, 3], [7, 7, 7, 3]];
/// Smooth edges, with what is in the picture.
const SMOOTH: u64 = 0x2F << 56 | NO_DITHER | 0x48;

/// Half of a pixel, over another one that is covered in part. How much each of the two counts
/// also depends on how steep they are.
#[test]
fn edges_mix_with_the_coverage_behind_them() {
    let expected = [
        (0x40, 0x8A4D_31E0),
        (0x80, 0xA356_31E0),
        (0xC0, 0xAD5A_31E0),
        (0xF0, 0xB15B_31E0),
    ];
    for (alpha, expected) in expected {
        let mut paper = Paper::new();
        paper.ram.write32(IMAGE + 4, BEHIND | 0x60);
        paper.combine([PRIMITIVE; 2]);
        paper.send(&[
            SMOOTH | 1 << 22 | 1 << 18,
            0x3A << 56 | 0xC864_3200 | alpha,
            0x36 << 56 | 6 << 44 | 4 << 32 | 4 << 12,
        ]);
        assert_eq!(paper.ram.read32(IMAGE + 4), expected, "alpha {alpha:x}");
    }
}

/// Two surfaces at the same depth. The second one is in front if both together do not cover
/// more than the pixel, and alpha takes from the coverage before that is looked at.
#[test]
fn depth_is_compared_with_the_coverage_that_alpha_leaves() {
    let solid = SMOOTH | 3 << 26 | 2 << 18 | 0x4000 | 3 << 8 | 1 << 2;
    for (alpha, is_drawn) in [(0x80, true), (0xFF, false)] {
        let mut paper = Paper::new();
        paper.ram.write32(IMAGE, BEHIND | 0x60);
        paper.combine([PRIMITIVE; 2]);
        let rectangle = 0x36 << 56 | 4 << 44 | 4 << 32;
        paper.send(&[
            0x3E << 56 | 0x4000,
            0x2E << 56 | 0x4000_0001,
            solid | 1 << 5,
            0x3A << 56 | u64::from(BEHIND) | 0xFF,
            rectangle,
            solid | 1 << 4 | 1 << 12,
            0x3A << 56 | 0xC864_3200 | alpha,
            rectangle,
        ]);
        let expected = if is_drawn { 0xC864_3200 } else { BEHIND };
        assert_eq!(paper.ram.read32(IMAGE), expected | 0x60, "alpha {alpha:x}");
    }
}

/// The long edge of this triangle moves outward. Colours are exact to the last bit.
#[test]
fn colours_count_from_where_the_edge_is_farthest_out() {
    let triangle = [
        0x0C00_001A_0009_0006,
        0x0000_3762_0006_9DE0,
        0x000D_DCDC_0002_A1B9,
        0x0019_2749_FFEC_0CE0,
        0x008B_004C_0024_00FF,
        0xFFFC_0000_FFF6_0000,
        0x1999_9999_9999_0000,
        0xAF41_CD92_436D_0000,
        0x0003_001C_000A_0000,
        0x000C_001A_0024_0000,
        0xCCCC_CCCC_CCCC_0000,
        0x867A_AFC8_6C9C_0000,
    ];
    let expected = [
        0xBE_7BB9, 0xBA_7CB0, 0xB7_7DA6, 0xB4_7E9C, 0xB0_7E93, 0xAD_7F89, 0xAA_807F, 0xA6_8175,
    ];
    let mut paper = Paper::new();
    paper.send(&[
        0x2D << 56 | WIDTH << 14 | 8 << 2,
        0x2F << 56 | NO_DITHER | 3 << 26 | 2 << 18 | 0x4000,
    ]);
    paper.combine([SHADE; 2]);
    paper.pipeline.command(&triangle, &mut paper.ram);
    let line = IMAGE + 3 * WIDTH as u32 * 4;
    let line = [6, 7, 8, 9, 10, 11, 12, 13].map(|x| paper.ram.read32(line + x * 4) >> 8);
    assert_eq!(line, expected);
}

/// The border on the right belongs to what is filled and copied. What is copied begins with the
/// first texel also if the left side is cut off.
#[test]
fn borders_of_fills_and_copies() {
    let mut paper = Paper::new();
    paper.send(&[
        0x3F << 56 | 2 << 51 | (WIDTH - 1) << 32 | u64::from(IMAGE),
        0x2D << 56 | 8 << 44 | 16 << 12 | 1 << 2,
        0x2F << 56 | 3 << 52,
        0x37 << 56 | 0xABCD_ABCD,
        0x36 << 56 | 127 << 44,
    ]);
    let filled = |paper: &Paper| {
        let pixels = (0..WIDTH as u32).map(|x| paper.ram.read16(IMAGE + x * 2));
        pixels.collect::<Vec<u16>>()
    };
    let is_filled = filled(&paper)
        .iter()
        .map(|v| *v == 0xABCD)
        .collect::<Vec<_>>();
    let expected = (0..WIDTH).map(|x| (2..=4).contains(&x)).collect::<Vec<_>>();
    assert_eq!(is_filled, expected);

    for n in 0..32 {
        paper.ram.write16(TEXTURE + n * 2, n as u16);
    }
    paper.send(&[
        0x3D << 56 | 2 << 51 | 31 << 32 | u64::from(TEXTURE),
        0x35 << 56 | 2 << 51 | 8 << 41,
        0x34 << 56 | 124 << 12,
        0x2F << 56 | 2 << 52,
    ]);
    let rectangle = [0x24 << 56 | 124 << 44, 4 << 26 | 1 << 10];
    paper.pipeline.command(&rectangle, &mut paper.ram);
    assert_eq!(filled(&paper)[2..=4], [0, 1, 2]);
}
