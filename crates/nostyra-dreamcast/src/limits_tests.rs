//! Lists that no game has, but a damaged state may: a picture has to end soon all the same.

use crate::pvr::{reg, Pvr};

const REGIONS: u32 = 0x10_0000;
const LISTS: u32 = 0x18_0000;
const SIDES: u32 = 0x1C_0000;
const DATA: u32 = 0x20_0000;
const PICTURE: u32 = 0x60_0000;
/// Instead of a list.
const NONE: u32 = 1 << 31;
/// Entries of a list that is there, or `None` for one without an end.
type Length = Option<Option<u32>>;

const TILES: u32 = 300;
/// What a picture with so many tiles may cost.
const MOST: u64 = ((1 << 31) / TILES as u64) * TILES as u64;
/// Six triangles that share corners, without anything but places.
const STRIP: u32 = 0x7E00_0000;

fn put(pvr: &mut Pvr, at: u32, words: &[u32]) {
    for (at, word) in (at..).step_by(4).zip(words) {
        pvr.vram.write32(at, *word);
    }
}

/// Eight corners far outside, so that each triangle covers the whole picture. Odd ones lean:
/// they lie before and behind each other.
fn strip(pvr: &mut Pvr, at: u32, mode: u32, color: Option<u32>, depth: f32, lean: f32) {
    // In front of what is as far away, or nearer.
    put(pvr, at, &[6 << 29, mode, 0]);
    let mut at = at + 12;
    for i in 0..8 {
        let [x, y] = [[-4000.0, -4000.0], [9000.0, -4000.0], [-4000.0, 9000.0]][i % 3];
        let z = depth + lean * (i % 3) as f32;
        put(pvr, at, &[x, y, z].map(f32::to_bits));
        at += 12;
        if let Some(color) = color {
            put(pvr, at, &[color]);
            at += 4;
        }
    }
}

/// The effort for a picture, and the picture. Its tiles all have the same lists: opaque,
/// translucent and translucent volumes. Each is a number of entries, or `None` for a list without an end.
/// The opaque ones may be those with holes.
fn draw(has_holes: bool, lists: [Length; 3], lean: f32, threads: usize) -> (u64, Vec<u8>) {
    let mut pvr = Pvr::new();
    pvr.renderer.set_threads(threads, &mut pvr.vram);
    for (register, value) in [
        (reg::PARAMETERS, 0),
        (reg::REGIONS, REGIONS),
        (reg::DRAW_CONTROL, 6),
        (reg::DRAW_STRIDE, 320),
        (reg::DRAW_1, PICTURE),
        (reg::CLIP_X, 639 << 16),
        (reg::CLIP_Y, 479 << 16),
        (reg::FORMAT, 1 << 21),
        (reg::SHADOW, 0x180),
    ] {
        pvr.registers.set(register, value);
    }
    let glass = 4 << 29 | 5 << 26 | 1 << 20;
    strip(&mut pvr, DATA, glass, Some(0x80FF_FFFF), 0.5, lean);
    strip(&mut pvr, DATA + 0x400, glass, Some(0x8080_40FF), 0.6, -lean);
    strip(&mut pvr, DATA + 0x800, 0, None, 0.7, 0.0);
    strip(
        &mut pvr,
        DATA + 0xC00,
        1 << 29 | 1 << 20,
        Some(0xFF80_4020),
        0.4,
        0.0,
    );
    let colored = STRIP | 1 << 24 | 1 << 21;
    let kinds = [
        (LISTS + 0x2_0000, [colored | ((DATA + 0xC00) / 4); 2]),
        (
            LISTS,
            [colored | (DATA / 4), colored | ((DATA + 0x400) / 4)],
        ),
        (SIDES, [STRIP | ((DATA + 0x800) / 4); 2]),
    ];
    let places = [0, 1, 2].map(|i| {
        let ((start, entries), Some(count)) = (kinds[i], lists[i]) else {
            return NONE;
        };
        let written = count.unwrap_or(2);
        for n in 0..written {
            put(&mut pvr, start + n * 4, &[entries[n as usize & 1]]);
        }
        let end = if count.is_some() {
            0xF000_0000
        } else {
            0xE000_0000 | start
        };
        put(&mut pvr, start + written * 4, &[end]);
        start
    });
    for tile in 0..TILES {
        let last = u32::from(tile == TILES - 1) << 31;
        let head = last | (tile / 20) << 8 | (tile % 20) << 2;
        let mut words = [head, places[0], NONE, places[1], places[2], NONE];
        if has_holes {
            words.swap(1, 5);
        }
        put(&mut pvr, REGIONS + tile * 24, &words);
    }
    pvr.renderer.begin(&pvr.registers, &mut pvr.vram);
    pvr.renderer.finish(&mut pvr.vram);
    let effort = pvr.renderer.work.effort;
    (effort, pvr.vram.data[PICTURE as usize..].to_vec())
}

type Heap = (&'static str, bool, [Length; 3], f32);

/// The names tell how many entries there are, of six triangles each.
const HEAPS: [Heap; 8] = [
    (
        "opaque without an end",
        false,
        [Some(None), None, None],
        0.0,
    ),
    (
        "with holes, without an end",
        true,
        [Some(None), None, None],
        0.0,
    ),
    ("100 with holes", true, [Some(Some(100)), None, None], 0.0),
    ("glass without an end", false, [None, Some(None), None], 0.0),
    ("100 of glass", false, [None, Some(Some(100)), None], 0.0),
    ("40 leaning", false, [None, Some(Some(40)), None], 0.1),
    (
        "40 behind 40 sides",
        false,
        [None, Some(Some(40)), Some(Some(40))],
        0.0,
    ),
    (
        "40 leaning behind sides without an end",
        false,
        [None, Some(Some(40)), Some(None)],
        0.1,
    ),
];

/// Each heap uses up what every tile may cost, and nothing goes beyond that.
#[test]
fn heaps_of_shapes_have_a_fixed_price() {
    for (name, has_holes, lists, lean) in HEAPS {
        let (effort, _) = draw(has_holes, lists, lean, 2);
        assert_eq!(effort, MOST, "{name}");
    }
    let (effort, _) = draw(false, [None, Some(Some(40)), None], 0.0, 0);
    assert!(effort < MOST, "{effort}");
}

#[test]
fn heaps_look_the_same_with_any_number_of_threads() {
    let (_, _, lists, lean) = HEAPS[6];
    assert!(draw(false, lists, lean, 0) == draw(false, lists, lean, 3));
}
