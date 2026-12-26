//! The clip of whole tiles that programs give their polygons: section 3.7.3.3 of the system's
//! manual, and number 27 in its table 9-4 of what the chip does otherwise.

use crate::list_kit::{Lists, ADD, ALL, HALF, LIGHT, OPAQUE, OPAQUE_VOLUMES, SHADED, SOLID};

const INSIDE: u32 = 2 << 16;
const OUTSIDE: u32 = 3 << 16;
/// The other settings of the control word's middle byte count.
const GROUP: u32 = 1 << 23;
const BACK: u32 = LIGHT & 0xFF_FFFF;
const RED: u32 = 0xFF_0000;

/// A rectangle over all tiles after a clip: left, top, right, bottom.
fn draw(clip: [u32; 4], bits: u32) -> [u32; 8] {
    let mut lists = Lists::default();
    let [left, top, right, bottom] = clip;
    lists.blocks[OPAQUE as usize].push([1 << 29, 0, 0, 0, left, top, right, bottom]);
    lists.strip(OPAQUE, bits, [SOLID; 2], ALL, 0.1, [0xFF00_0000 | RED; 2]);
    lists.draw(0)
}

/// The tiles that are red, one digit per tile: the upper row, then the lower one.
fn red(clip: [u32; 4], bits: u32) -> u32 {
    draw(clip, bits).into_iter().fold(0, |tiles, color| {
        assert!(color == RED || color == BACK, "{color:06X}");
        tiles << 4 | u32::from(color == RED)
    })
}

#[test]
fn polygons_stay_inside_or_outside_of_the_clip() {
    for (clip, inside) in [
        ([1, 0, 2, 0], 0x0110_0000),
        ([1, 0, 2, 1], 0x0110_0110),
        ([0, 1, 9, 9], 0x0000_1111),
        ([0, 0, 0, 0], 0x1000_0000),
        ([0, 0, 3, 1], 0x1111_1111),
        ([5, 5, 9, 9], 0),
    ] {
        assert_eq!(red(clip, 0), 0x1111_1111, "{clip:?}");
        assert_eq!(red(clip, INSIDE), inside, "{clip:?}");
        assert_eq!(red(clip, OUTSIDE), 0x1111_1111 - inside, "{clip:?}");
    }
}

/// The manual first says that these bits stay as they were in heads without bit 23. The chip
/// looks at those of every head, and the manual then asks programs to set them each time.
#[test]
fn every_head_says_whether_there_is_a_clip() {
    let sides = |second: u32| {
        let mut lists = Lists::default();
        lists.flat(OPAQUE, SHADED, 0.1, LIGHT);
        let list = OPAQUE_VOLUMES;
        lists.blocks[list as usize].push([1 << 29, 0, 0, 0, 0, 0, 1, 1]);
        let mut add = |bits: u32, corners: [[f32; 2]; 3], effect: u32| {
            let head = lists.blocks[list as usize].len();
            lists.side(list, corners, 0.2, effect);
            lists.blocks[list as usize][head][0] |= bits;
        };
        add(GROUP | INSIDE, [[0.0, 0.0], [128.0, 0.0], [0.0, 64.0]], 0);
        add(second, [[128.0, 0.0], [128.0, 64.0], [0.0, 64.0]], ADD);
        lists.draw(HALF)
    };
    let dark = 0x60_4020;
    assert_eq!(sides(INSIDE)[..4], [dark, dark, BACK, BACK]);
    assert_eq!(sides(GROUP | INSIDE), sides(INSIDE));
    let without = sides(0);
    assert_eq!(without[5..], [dark; 3], "{without:06X?}");
}
