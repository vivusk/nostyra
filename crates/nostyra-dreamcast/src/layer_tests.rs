//! Layers that programs put together: bump maps, the chip's second buffer, and textures between
//! two sizes. The rules come from sections 3.4.6.1, 3.4.7.2 and 3.4.7.3 of the system's manual.

use crate::list_kit::{
    fit, Lists, Rect, ADD, ALL, GLASS, HALF, LIGHT, OPAQUE, OPAQUE_VOLUMES, SHADED, SOLID,
    TRANSLUCENT, TWICE,
};

/// Where the textures of the tests are.
const TEXTURE: u32 = 0x60_0000;
const RGB565: u32 = 1 << 27;
const BUMP: u32 = 4 << 27;
const LEVELS: u32 = 1 << 31;

/// How a texture and the colour come together.
const DECAL: u32 = 0;
const DECAL_ALPHA: u32 = 2 << 6;
/// Read from the second buffer, and write to it.
const FROM_APART: u32 = 1 << 25;
const TO_APART: u32 = 1 << 24;
/// The sizes of a texture count as they are.
const AS_IT_IS: u32 = 4 << 8;
const BETWEEN_FOUR: u32 = 1 << 13;
const FIRST_SIZE: u32 = 2 << 13;
const SECOND_SIZE: u32 = 3 << 13;

/// Blending by what is there: nothing of it counts; the product of both; the sum.
const REPLACE: u32 = 1 << 29 | 2 << 22 | 1 << 20;
const PRODUCT: u32 = 2 << 29 | 2 << 22 | 1 << 20;
const SUM: u32 = 1 << 29 | 1 << 26 | 2 << 22 | 1 << 20;

fn word(at: u32, kind: u32) -> u32 {
    at >> 3 | kind
}

fn tile(number: u32) -> Rect {
    let left = number as f32 * 32.0;
    [left, 0.0, left + 32.0, 64.0]
}

#[test]
fn bump_maps_are_as_bright_as_the_light_falls() {
    // The texel (how steep, which way), the light, and the grey that comes out.
    let cases = [
        // From the side: toward it, a quarter turn away, and straight up.
        ([0, 0], 0x0000_FF00, 255),
        ([0, 64], 0x0000_FF00, 0),
        ([0, 64], 0x0000_FF40, 255),
        ([255, 0], 0x0000_FF00, 0),
        // From above, and what is always there.
        ([255, 9], 0x00FF_0000, 255),
        ([128, 9], 0x00FF_0000, 180),
        ([0, 128], 0x8000_4000, 64),
        ([0, 0], 0x8000_FF00, 255),
    ];
    for cases in cases.chunks(4) {
        for filter in [0, BETWEEN_FOUR] {
            let mut lists = Lists::default();
            for (i, ([up, around], light, _)) in (0..).zip(cases) {
                let at = TEXTURE + i * 0x100;
                let texel = up << 8 | around;
                lists.textures.push((at, vec![texel << 16 | texel; 32]));
                let words = [SOLID | DECAL_ALPHA | filter, word(at, BUMP)];
                lists.textured(
                    OPAQUE,
                    words,
                    tile(i),
                    0.1,
                    fit([1.0; 2]),
                    [0xFF00_0000, *light],
                );
            }
            let colors = lists.draw(0);
            for (color, (.., grey)) in colors.iter().zip(cases) {
                assert_eq!(*color, grey * 0x01_0101, "{cases:X?}");
            }
        }
    }
}

/// Every triangle of a strip has the light of its last corner.
#[test]
fn the_last_corner_has_the_light() {
    let mut lists = Lists::default();
    lists.textures.push((TEXTURE, vec![0; 32]));
    let words = [SOLID | DECAL_ALPHA, word(TEXTURE, BUMP)];
    lists.textured(OPAQUE, words, ALL, 0.1, fit([1.0; 2]), [0xFF00_0000, 0]);
    let blocks = &mut lists.blocks[OPAQUE as usize];
    // The strip's head comes first. Its two triangles end with these.
    blocks[3][7] = 0x4000_0000;
    blocks[4][7] = 0x8000_0000;
    let colors = lists.draw(0);
    assert_eq!(colors[0], 0x40_4040);
    assert_eq!(colors[7], 0x80_8080);
}

/// Texels on opposite sides of a full turn face the same way. Their angles must not be mixed.
#[test]
fn filters_mix_the_light_and_not_the_angles() {
    let mut lists = Lists::default();
    lists.textures.push((TEXTURE, vec![0x00FE_0002; 32]));
    let words = [SOLID | DECAL_ALPHA | BETWEEN_FOUR, word(TEXTURE, BUMP)];
    lists.textured(
        OPAQUE,
        words,
        ALL,
        0.1,
        fit([3.3; 2]),
        [0xFF00_0000, 0xFF00],
    );
    assert!(lists.draw(0).iter().all(|color| color & 0xFF >= 254));
}

#[test]
fn layers_are_put_together_apart_and_then_drawn_as_one() {
    let mut lists = Lists::default();
    let layer = |lists: &mut Lists, mode: u32, first: u32, count: u32, color: u32| {
        let rect = [
            first as f32 * 32.0,
            0.0,
            (first + count) as f32 * 32.0,
            64.0,
        ];
        lists.strip(TRANSLUCENT, 0, [mode; 2], rect, 0.1, [color; 2]);
    };
    // Tiles 0 and 1 have both layers, 2 has one that nobody uses, 3 has none.
    layer(&mut lists, REPLACE | TO_APART, 0, 3, 0xFFFF_8000);
    layer(&mut lists, PRODUCT | TO_APART, 0, 2, 0x8080_FFFF);
    // The colour of the last one does not count, neither does its alpha.
    layer(&mut lists, GLASS | FROM_APART, 0, 2, 0xFF12_3456);
    layer(&mut lists, GLASS | FROM_APART, 3, 1, 0xFF12_3456);
    let colors = lists.draw(0);
    let back = LIGHT & 0xFF_FFFF;
    // 80 80 80 00 over C0 80 40, half and half.
    let mixed = 0xA0_8020;
    assert_eq!(colors[..4], [mixed, mixed, back, back], "{colors:06X?}");
}

/// A texture of 8 by 8 with a colour for each of its four sizes, from the largest one.
fn sizes(colors: [u32; 4]) -> Vec<u32> {
    let mut texels = vec![0_u16; 3];
    for (bits, color) in (0..4).zip(colors.iter().rev()) {
        texels.resize(texels.len() + (1 << (2 * bits)), *color as u16);
    }
    texels
        .chunks(2)
        .map(|pair| u32::from(pair[0]) | u32::from(pair[1]) << 16)
        .collect()
}

const RED: u32 = 0xF800;
const GREEN: u32 = 0x07E0;
const BLUE: u32 = 0x001F;
const WHITE: u32 = 0xFFFF;

/// The picture with one size, the other one, and both, with so many texels from dot to dot.
fn between_sizes(per_dot: [f32; 2], levels: u32) -> [u32; 3] {
    [
        &[(OPAQUE, SOLID | FIRST_SIZE)][..],
        &[(OPAQUE, SOLID | SECOND_SIZE)],
        &[
            (OPAQUE, SOLID | FIRST_SIZE),
            (TRANSLUCENT, SUM | SECOND_SIZE),
        ],
    ]
    .map(|passes| {
        let mut lists = Lists::default();
        let texels = if levels == 0 {
            vec![WHITE << 16 | WHITE; 32]
        } else {
            sizes([RED, GREEN, BLUE, WHITE])
        };
        lists.textures.push((TEXTURE, texels));
        for &(list, mode) in passes {
            let words = [mode | DECAL | AS_IT_IS, word(TEXTURE, RGB565 | levels)];
            let size = fit([per_dot[0] * 16.0, per_dot[1] * 8.0]);
            lists.textured(list, words, ALL, 0.5, size, [0xFFFF_FFFF, 0]);
        }
        let colors = lists.draw(0);
        assert!(colors.iter().all(|color| *color == colors[0]));
        colors[0]
    })
}

#[test]
fn two_sizes_of_a_texture_add_up_to_what_lies_between() {
    // Half way from one texel per dot to two, and a quarter of the way from two to four.
    assert_eq!(
        between_sizes([1.5, 1.0], LEVELS),
        [0x7F_0000, 0x00_8000, 0x7F_8000]
    );
    assert_eq!(
        between_sizes([1.0, 2.5], LEVELS),
        [0x00_BF00, 0x00_0040, 0x00_BF40]
    );
    // Larger than in memory, and smaller than the smallest size.
    assert_eq!(between_sizes([0.7; 2], LEVELS), [0xFF_0000, 0, 0xFF_0000]);
    let [first, second, both] = between_sizes([12.0; 2], LEVELS);
    assert_eq!([first + second, both], [0xFF_FFFF; 2]);
    // Without sizes, each time the whole texture.
    let [first, second, _] = between_sizes([1.5, 1.0], 0);
    assert_eq!([first, second], [0xFF_FFFF; 2]);
}

/// The way over the texture counts, not only across or down.
#[test]
fn texels_from_dot_to_dot_are_counted_along_the_way() {
    let mut lists = Lists::default();
    lists
        .textures
        .push((TEXTURE, sizes([RED, GREEN, BLUE, WHITE])));
    let mode = SOLID | DECAL | AS_IT_IS;
    // Across, 1.5 texels in both directions make 2.1; down, there are fewer.
    let places = [[0.0, 0.0], [128.0, 128.0], [-32.0, 32.0], [96.0, 160.0]];
    let places = places.map(|[u, v]| [u * 1.5 / 8.0, v * 1.5 / 8.0]);
    let words = [mode, word(TEXTURE, RGB565 | LEVELS)];
    lists.textured(OPAQUE, words, ALL, 0.5, places, [0xFFFF_FFFF, 0]);
    assert_eq!(lists.draw(0), [0x00_FF00; 8]);
}

/// Bump maps with two volumes have a light of their own for each.
#[test]
fn volumes_change_the_light_of_bump_maps() {
    let mut lists = Lists::default();
    lists.textures.push((TEXTURE, vec![0; 32]));
    let words = [SOLID | DECAL_ALPHA, word(TEXTURE, BUMP)];
    let blocks = &mut lists.blocks[OPAQUE as usize];
    let control = 0x8080_000C | SHADED | TWICE;
    blocks.push([
        control,
        6 << 29,
        words[0],
        words[1],
        words[0],
        words[1],
        0,
        0,
    ]);
    for (i, [x, y]) in [[0.0, 0.0], [128.0, 0.0], [0.0, 64.0], [128.0, 64.0_f32]]
        .into_iter()
        .enumerate()
    {
        let end = u32::from(i == 3) << 28;
        let [x, y, z] = [x, y, 0.1].map(f32::to_bits);
        // Only what is always there, a quarter and a half.
        blocks.push([7 << 29 | end, x, y, z, 0, 0, 0xFF00_0000, 0x4000_0000]);
        blocks.push([0, 0, 0xFF00_0000, 0x8000_0000, 0, 0, 0, 0]);
    }
    lists.volume(OPAQUE_VOLUMES, tile(1), &[0.2], ADD);
    assert_eq!(
        lists.draw(HALF & !(1 << 8))[..3],
        [0x40_4040, 0x80_8080, 0x40_4040]
    );
}

/// Of two opaque layers apart, the nearer one is there: it replaces, and never blends.
#[test]
fn opaque_layers_go_to_the_second_buffer_too() {
    let mut lists = Lists::default();
    let rect = [0.0, 0.0, 64.0, 64.0];
    let apart = SOLID | TO_APART;
    lists.strip(OPAQUE, 0, [SOLID; 2], ALL, 0.1, [0xFF00_00FF; 2]);
    lists.strip(OPAQUE, 0, [apart; 2], rect, 0.3, [0x80FF_4020; 2]);
    lists.strip(OPAQUE, 0, [apart; 2], rect, 0.2, [0xFF00_FF00; 2]);
    // Shown in tiles 0 and 2 only. Nothing is apart in the latter.
    for number in [0, 2] {
        let mode = REPLACE | FROM_APART;
        lists.strip(TRANSLUCENT, 0, [mode; 2], tile(number), 0.4, [LIGHT; 2]);
    }
    let colors = lists.draw(0);
    assert_eq!(colors[..4], [0xFF_4020, 0, 0, 0x00_00FF], "{colors:06X?}");
}

/// Places in a texture that are no numbers, on the way between two sizes: computers do not
/// agree on the bits of what comes out, and no bit of it may count.
#[test]
fn places_that_are_no_numbers_have_the_same_weight_everywhere() {
    for bits in [
        0x7F81_2345,
        0x7FC4_0000,
        0xFFA8_8000,
        0x7FD5_5555,
        0x7F80_0000,
    ] {
        for (mode, expected) in [(FIRST_SIZE, 0xFF_FFFF), (SECOND_SIZE, 0)] {
            let mut lists = Lists::default();
            lists.textures.push((TEXTURE, sizes([WHITE; 4])));
            let words = [SOLID | mode | AS_IT_IS, word(TEXTURE, RGB565 | LEVELS)];
            let places = [[f32::from_bits(bits); 2]; 4];
            lists.textured(OPAQUE, words, ALL, 0.5, places, [0xFFFF_FFFF, 0]);
            assert_eq!(lists.draw(0), [expected; 8], "{bits:X} {mode:X}");
        }
    }
}
