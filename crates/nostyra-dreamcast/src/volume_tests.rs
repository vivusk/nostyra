//! Volumes from the list of a program to the colours on the screen. What the rules are comes
//! from section 3.4.5 of the system's manual; Flycast draws the opaque ones of them alike.

use crate::list_kit::{
    Lists, Rect, ADD, ALL, GLASS, HALF, LIGHT, OPAQUE, OPAQUE_VOLUMES, PUNCH_THROUGH, SHADED,
    SOLID, TAKE_AWAY, TRANSLUCENT, TRANSLUCENT_VOLUMES, TWICE,
};

const BRIGHT: u32 = 0x00C0_8040;
const DARK: u32 = 0x0060_4020;

/// Whether the four upper tiles are dark, after `add` has put volumes before a wall.
fn is_dark(add: impl Fn(&mut Lists)) -> [bool; 4] {
    let mut lists = Lists::default();
    lists.flat(OPAQUE, SHADED, 0.1, LIGHT);
    add(&mut lists);
    let colors = lists.draw(HALF);
    std::array::from_fn(|tile| match colors[tile] {
        BRIGHT => false,
        DARK => true,
        color => panic!("{color:06X}"),
    })
}

/// So many tiles from the left.
fn tiles(first: u32, count: u32) -> Rect {
    [
        first as f32 * 32.0,
        0.0,
        (first + count) as f32 * 32.0,
        64.0,
    ]
}

#[test]
fn dots_are_inside_behind_an_odd_number_of_sides() {
    let dark =
        |depths: &[f32]| is_dark(|lists| lists.volume(OPAQUE_VOLUMES, tiles(1, 2), depths, ADD));
    let middle = [false, true, true, false];
    assert_eq!(dark(&[0.2]), middle);
    assert_eq!(dark(&[0.05]), [false; 4]);
    // In the same place is not in front.
    assert_eq!(dark(&[0.1]), [false; 4]);
    assert_eq!(dark(&[0.2, 0.05]), middle);
    assert_eq!(dark(&[0.2, 0.15]), [false; 4]);
    assert_eq!(dark(&[0.2, 0.15, 0.12]), middle);
}

#[test]
fn volumes_add_to_the_area_and_take_away_in_their_order() {
    let list = OPAQUE_VOLUMES;
    let dark = |steps: &[(u32, u32, u32)]| {
        is_dark(|lists| {
            for &(first, count, effect) in steps {
                lists.volume(list, tiles(first, count), &[0.2], effect);
            }
        })
    };
    // Twice inside is still inside.
    assert_eq!(dark(&[(0, 2, ADD), (1, 2, ADD)]), [true, true, true, false]);
    assert_eq!(
        dark(&[(0, 3, ADD), (1, 1, TAKE_AWAY)]),
        [true, false, true, false]
    );
    assert_eq!(
        dark(&[(1, 1, TAKE_AWAY), (0, 3, ADD)]),
        [true, true, true, false]
    );
    assert_eq!(dark(&[(0, 4, TAKE_AWAY)]), [false; 4]);
    // Without a last side a volume does nothing, but the next one goes on with it.
    assert_eq!(dark(&[(0, 4, 0)]), [false; 4]);
    assert_eq!(dark(&[(0, 2, 0), (1, 2, ADD)]), [true, false, true, false]);
}

/// The last side ends the volume for all tiles, also where it is not itself.
#[test]
fn a_volume_ends_in_every_tile_that_it_touches() {
    let dark = is_dark(|lists| {
        let list = OPAQUE_VOLUMES;
        lists.side(list, [[0.0, 0.0], [64.0, 0.0], [0.0, 64.0]], 0.2, 0);
        lists.side(
            list,
            [[100.0, 40.0], [120.0, 40.0], [100.0, 60.0]],
            0.2,
            ADD,
        );
        // It must not go on with the one before.
        lists.volume(list, [0.0, 0.0, 1.0, 1.0], &[0.2], ADD);
    });
    assert_eq!(dark, [true, false, false, false]);
}

#[test]
fn only_polygons_that_want_it_get_dark() {
    for (list, control) in [(OPAQUE, 0), (OPAQUE, SHADED), (PUNCH_THROUGH, SHADED)] {
        let mut lists = Lists::default();
        lists.flat(list, control, 0.1, LIGHT);
        lists.volume(OPAQUE_VOLUMES, tiles(0, 1), &[0.2], ADD);
        let expected = if control == 0 { BRIGHT } else { DARK };
        assert_eq!(lists.draw(HALF)[..2], [expected, BRIGHT]);
    }
}

/// The two kinds of volumes do not touch each other's polygons, and those for translucent ones
/// look at each layer alone.
#[test]
fn translucent_layers_have_volumes_of_their_own() {
    let draw = |list: u32, z: f32| {
        let mut lists = Lists::default();
        lists.flat(OPAQUE, SHADED, 0.1, 0xFF00_0000);
        lists.flat(TRANSLUCENT, SHADED, 0.2, 0x8000_00FF);
        lists.flat(TRANSLUCENT, SHADED, 0.3, 0x80FF_0000);
        lists.volume(list, tiles(0, 1), &[z], ADD);
        let colors = lists.draw(HALF);
        assert_eq!(colors[1], 0x0080_0040);
        colors[0]
    };
    assert_eq!(draw(TRANSLUCENT_VOLUMES, 0.15), 0x0080_0040);
    // Between both: only the one behind gets dark, and alpha stays as it is.
    assert_eq!(draw(TRANSLUCENT_VOLUMES, 0.25), 0x0080_0020);
    assert_eq!(draw(TRANSLUCENT_VOLUMES, 0.35), 0x0040_0020);
    assert_eq!(draw(OPAQUE_VOLUMES, 0.35), 0x0080_0040);
}

#[test]
fn polygons_can_have_other_colours_inside() {
    let mut lists = Lists::default();
    let colors = [LIGHT, 0xFF11_2233];
    lists.strip(OPAQUE, SHADED | TWICE, [SOLID; 2], ALL, 0.1, colors);
    lists.volume(OPAQUE_VOLUMES, tiles(1, 2), &[0.2], ADD);
    let (inside, outside) = (0x0011_2233, BRIGHT);
    assert_eq!(
        lists.draw(0),
        [outside, inside, inside, outside, outside, inside, inside, outside]
    );
    // Also another way to be put over what is there.
    let mut lists = Lists::default();
    lists.flat(OPAQUE, 0, 0.1, 0xFF00_0000);
    let colors = [0x80FF_FFFF, 0x80FF_FFFF];
    lists.strip(
        TRANSLUCENT,
        SHADED | TWICE,
        [GLASS, SOLID],
        ALL,
        0.2,
        colors,
    );
    lists.volume(TRANSLUCENT_VOLUMES, tiles(0, 1), &[0.3], ADD);
    assert_eq!(lists.draw(0)[..2], [0x00FF_FFFF, 0x0080_8080]);
}

#[test]
fn volumes_can_make_the_background_dark() {
    for has_shaded_back in [false, true] {
        let mut lists = Lists {
            has_shaded_back,
            ..Lists::default()
        };
        lists.volume(OPAQUE_VOLUMES, tiles(0, 1), &[0.2], ADD);
        let expected = if has_shaded_back { DARK } else { BRIGHT };
        assert_eq!(lists.draw(HALF)[..2], [expected, BRIGHT]);
    }
}

#[test]
fn what_a_program_has_sorted_has_no_volumes() {
    let mut lists = Lists {
        is_sorted: true,
        ..Lists::default()
    };
    lists.flat(TRANSLUCENT, SHADED, 0.2, 0xFFFF_0000);
    lists.volume(TRANSLUCENT_VOLUMES, tiles(0, 1), &[0.3], ADD);
    assert_eq!(lists.draw(HALF)[0], 0x00FF_0000);
}

/// Every corner keeps its own colour inside, however long the pieces of a strip are.
#[test]
fn strips_keep_the_colours_for_inside() {
    const SMOOTH: u32 = 2;
    let corners = [
        ([0.0, 0.0], 0xFF10_F080),
        ([0.0, 64.0], 0xFFF0_2040),
        ([40.0, 0.0], 0xFF30_60F0),
        ([50.0, 64.0], 0xFFC0_A010),
        ([90.0, 0.0], 0xFF20_D0D0),
        ([80.0, 64.0], 0xFFE0_10A0),
        ([128.0, 0.0], 0xFF50_50F0),
        ([128.0, 64.0], 0xFFF0_F000),
    ];
    let draw = |control: u32, strip: u32| {
        let mut lists = Lists::default();
        let blocks = &mut lists.blocks[OPAQUE as usize];
        let head = 0x8080_0000 | strip << 18 | SMOOTH | control;
        blocks.push([head, 6 << 29, SOLID, 0, SOLID, 0, 0, 0]);
        for (i, ([x, y], color)) in corners.into_iter().enumerate() {
            let end = u32::from(i + 1 == corners.len()) << 28;
            let [x, y, z] = [x, y, 0.1_f32].map(f32::to_bits);
            // With two sets the first is for outside, and another colour here.
            let own = if control == 0 {
                [0, 0, color]
            } else {
                [LIGHT, color, 0]
            };
            blocks.push([7 << 29 | end, x, y, z, own[0], own[1], own[2], 0]);
        }
        lists.volume(OPAQUE_VOLUMES, ALL, &[0.2], ADD);
        lists.draw(0)
    };
    let expected = draw(0, 3);
    assert_ne!(expected, [BRIGHT; 8]);
    for strip in 0..4 {
        assert_eq!(draw(SHADED | TWICE, strip), expected);
    }
}

/// Bits 28 and 27 of a side's first word hide it, like any triangle, by the direction of its
/// corners: 2 those against the clock, 3 those with it.
#[test]
fn sides_can_be_hidden_by_their_direction() {
    let with_clock = [[0.0, 0.0], [300.0, 0.0], [0.0, 300.0]];
    let against = [with_clock[0], with_clock[2], with_clock[1]];
    for (corners, hidden) in [(with_clock, 3), (against, 2)] {
        let dark = [0, 1, 2, 3].map(|mode| {
            is_dark(|lists| {
                lists.side(OPAQUE_VOLUMES, corners, 0.2, ADD);
                lists.blocks[OPAQUE_VOLUMES as usize][0][1] |= mode << 27;
            })[0]
        });
        assert_eq!(dark, [0, 1, 2, 3].map(|mode| mode != hidden));
    }
}

/// Two triangles far larger than the screen, which make one volume. A dot on the line between
/// them belongs to one of them: with both, or with none, it would not be inside.
#[test]
fn long_sides_have_no_gap_between_them() {
    for size in [500.0, 1000.0, 1100.0, 1400.0, 3000.0, 6000.0] {
        // Through the middles of tiles, a quarter of the way down the picture, and across.
        for lines in [
            [[-size, -size], [size, size]],
            [[size, -size], [-size, size]],
            [[size + 33.0, -size], [-size, size + 33.0]],
            [[-size, 16.5], [size, 16.5]],
            [[48.5, -size], [48.5, size]],
        ] {
            let [from, to] = lines;
            let across = [(to[1] - from[1]) * 4.0, (from[0] - to[0]) * 4.0];
            let [one, other] =
                [1.0, -1.0].map(|side| [16.0 + across[0] * side, 16.0 + across[1] * side]);
            let dark = is_dark(|lists| {
                lists.side(OPAQUE_VOLUMES, [from, to, one], 0.2, 0);
                lists.side(OPAQUE_VOLUMES, [to, from, other], 0.2, ADD);
            });
            assert_eq!(dark, [true; 4], "{size} {lines:?}");
        }
    }
}
