//! Volumes from the list of a program to the colours on the screen. What the rules are comes
//! from section 3.4.5 of the system's manual; Flycast draws the opaque ones of them alike.

use crate::pvr::{reg, Pvr};

const REGIONS: u32 = 0x10_0000;
const LISTS: u32 = 0x18_0000;
const DATA: u32 = 0x20_0000;
const PICTURE: u32 = 0x40_0000;
const ROW: u32 = 1280;
const WIDE: u32 = 4;
const HIGH: u32 = 2;

const OPAQUE: u32 = 0;
const OPAQUE_VOLUMES: u32 = 1;
const TRANSLUCENT: u32 = 2;
const TRANSLUCENT_VOLUMES: u32 = 3;
const PUNCH_THROUGH: u32 = 4;

/// The control word's bits: volumes matter, and there are two sets of colours.
const SHADED: u32 = 0x80;
const TWICE: u32 = 0x40;
/// Colours replace what is there, or are put over it by their alpha.
const SOLID: u32 = 1 << 29 | 2 << 22 | 1 << 20;
const GLASS: u32 = 4 << 29 | 5 << 26 | 2 << 22 | 1 << 20;
/// Half as bright, for the whole picture.
const HALF: u32 = 1 << 8 | 0x80;

const ADD: u32 = 1;
const TAKE_AWAY: u32 = 2;

type Rect = [f32; 4];
const ALL: Rect = [0.0, 0.0, 128.0, 64.0];

#[derive(Default)]
struct Lists {
    blocks: [Vec<[u32; 8]>; 5],
    /// Volumes matter for the background.
    has_shaded_back: bool,
    /// The program itself has sorted what is translucent.
    is_sorted: bool,
}

impl Lists {
    fn strip(
        &mut self,
        list: u32,
        control: u32,
        mode: [u32; 2],
        rect: Rect,
        z: f32,
        colors: [u32; 2],
    ) {
        let [left, top, right, bottom] = rect;
        let blocks = &mut self.blocks[list as usize];
        // Triangles one by one, so that every other one begins with an odd corner.
        blocks.push([
            0x8080_0000 | list << 24 | control,
            6 << 29,
            mode[0],
            0,
            mode[1],
            0,
            0,
            0,
        ]);
        let places = [(left, top), (right, top), (left, bottom), (right, bottom)];
        for (i, (x, y)) in places.into_iter().enumerate() {
            let end = u32::from(i == 3) << 28;
            let place = [x, y, z].map(f32::to_bits);
            let [outside, inside] = colors;
            // Those with one set of colours have them elsewhere.
            let own = if control & TWICE != 0 {
                [outside, inside, 0]
            } else {
                [0, 0, outside]
            };
            blocks.push([
                7 << 29 | end,
                place[0],
                place[1],
                place[2],
                own[0],
                own[1],
                own[2],
                0,
            ]);
        }
    }

    fn flat(&mut self, list: u32, control: u32, z: f32, color: u32) {
        let mode = if list == TRANSLUCENT { GLASS } else { SOLID };
        self.strip(list, control, [mode; 2], ALL, z, [color; 2]);
    }

    /// One side of a volume; `effect` is 0 if others follow.
    fn side(&mut self, list: u32, corners: [[f32; 2]; 3], z: f32, effect: u32) {
        let is_last = u32::from(effect != 0) * 0x40;
        let blocks = &mut self.blocks[list as usize];
        blocks.push([
            0x8000_0000 | list << 24 | is_last,
            effect << 29,
            0,
            0,
            0,
            0,
            0,
            0,
        ]);
        let [a, b, c] = corners.map(|[x, y]| [x, y, z].map(f32::to_bits));
        blocks.push([15 << 28, a[0], a[1], a[2], b[0], b[1], b[2], c[0]]);
        blocks.push([c[1], c[2], 0, 0, 0, 0, 0, 0]);
    }

    /// Rectangles at these distances, together one volume.
    fn volume(&mut self, list: u32, [left, top, right, bottom]: Rect, depths: &[f32], effect: u32) {
        for (i, &z) in depths.iter().enumerate() {
            let effect = if i + 1 == depths.len() { effect } else { 0 };
            self.side(list, [[left, top], [right, top], [left, bottom]], z, 0);
            self.side(
                list,
                [[right, top], [right, bottom], [left, bottom]],
                z,
                effect,
            );
        }
    }

    /// The colours, with 32 bits, in the middles of the picture's eight tiles.
    fn draw(&self, shadow: u32) -> [u32; 8] {
        let mut pvr = Pvr::new();
        for (register, value) in [
            (reg::PARAMETERS, DATA),
            (reg::REGIONS, REGIONS),
            (reg::SHADOW, shadow),
            (reg::DRAW_CONTROL, 6),
            (reg::DRAW_STRIDE, ROW / 8),
            (reg::DRAW_1, PICTURE),
            (reg::CLIP_X, 639 << 16),
            (reg::CLIP_Y, 479 << 16),
            (reg::FORMAT, 1 << 21),
            (reg::BACK, 1 << 24 | u32::from(self.has_shaded_back) << 27),
            (reg::ALPHA_LIMIT, 1),
            (reg::LISTS_BASE, LISTS),
            (reg::LISTS_FIRST, LISTS + 5 * WIDE * HIGH * 128),
            (reg::LISTS_LIMIT, DATA),
            (reg::DATA_BASE, DATA + 0x1000),
            (reg::DATA_LIMIT, PICTURE),
            (reg::TILE_CLIP, (HIGH - 1) << 16 | (WIDE - 1)),
            (reg::LISTS_CONTROL, 0x3_3333),
        ] {
            pvr.registers.set(register, value);
        }
        for tile in 0..WIDE * HIGH {
            let last = u32::from(tile == WIDE * HIGH - 1) << 31;
            let at = REGIONS + tile * 24;
            pvr.vram.write32(
                at,
                last | u32::from(self.is_sorted) << 29 | (tile / WIDE) << 8 | (tile % WIDE) << 2,
            );
            for list in 0..5 {
                let start = LISTS + (list * WIDE * HIGH + tile) * 128;
                pvr.vram.write32(at + 4 + list * 4, start);
            }
        }
        // The background: three words, then corners.
        let corners = [[0.0, 0.0], [128.0, 0.0], [0.0, 64.0]];
        let corners = corners.map(|[x, y]: [f32; 2]| [x.to_bits(), y.to_bits(), 0, LIGHT]);
        let back = [0, SOLID, 0];
        for (at, word) in (DATA..)
            .step_by(4)
            .zip(back.iter().chain(corners.as_flattened()))
        {
            pvr.vram.write32(at, *word);
        }
        pvr.start_tiles();
        for blocks in self.blocks.iter().filter(|blocks| !blocks.is_empty()) {
            blocks.iter().for_each(|block| pvr.tiles.push(*block));
            pvr.tiles.push([0; 8]);
        }
        pvr.sort_tiles();
        pvr.renderer.begin(&pvr.registers, &mut pvr.vram);
        pvr.renderer.finish(&mut pvr.vram);
        std::array::from_fn(|tile| {
            let (x, y) = (tile as u32 % WIDE * 32 + 16, tile as u32 / WIDE * 32 + 16);
            let at = (PICTURE + y * ROW + x * 4) as usize;
            pvr.vram.read32(at as u32) & 0x00FF_FFFF
        })
    }
}

const LIGHT: u32 = 0xFFC0_8040;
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
