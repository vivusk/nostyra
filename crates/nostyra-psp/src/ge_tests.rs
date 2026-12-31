//! Lists that draw where memory ends, and textures that change under the engine.

use super::*;
use crate::memory::MemoryBox;

const LIST: u32 = 0x0880_0000;
const VERTICES: u32 = 0x0890_0000;
// Without a test of the stencil, alpha stays as it was.
const RED: u32 = 0xFF;
const GREEN: u32 = 0xFF00;

struct Desk {
    ge: Ge,
    memory: MemoryBox,
    commands: Vec<u32>,
    vertices: u32,
}

impl Desk {
    /// Draws into a picture with 32 bits per dot, on `helpers` threads more.
    fn new(place: u32, stride: u32, helpers: usize) -> Self {
        let mut desk = Self {
            ge: Ge::new(),
            memory: MemoryBox::new(),
            commands: Vec::new(),
            vertices: VERTICES,
        };
        desk.ge.renderer.set_threads(helpers);
        desk.set(cmd::FRAME, place);
        desk.set(cmd::FRAME_STRIDE, 4 << 16 | stride);
        desk.set(cmd::FRAME_FORMAT, 3);
        for command in [cmd::REGION_TO, cmd::CLIP_TO] {
            desk.set(command, 271 << 10 | 479);
        }
        desk.set(cmd::DEPTH_RANGE + 1, 0xFFFF);
        desk
    }

    fn set(&mut self, command: usize, value: u32) {
        self.commands.push((command as u32) << 24 | value);
    }

    /// Uses a texture as it is, with 32 bits per texel.
    fn texture(&mut self, address: u32, stride: u32, bits: u32) {
        self.set(cmd::HAS_TEXTURE, 1);
        self.set(cmd::TEXTURE_AT, address & 0xFF_FFFF);
        self.set(cmd::TEXTURE_STRIDE, address >> 8 & 0xF_0000 | stride);
        self.set(cmd::TEXTURE_SIZE, bits << 8 | bits);
        self.set(cmd::TEXTURE_FORMAT, 3);
        // Instead of the colour of the face, with alpha.
        self.set(cmd::FUNCTION, 1 << 8 | 3);
    }

    /// A rectangle, with the texel at `from` in its first dot.
    fn rectangle(&mut self, from: [u16; 2], corners: [[u16; 2]; 2], color: u32) {
        let mut bytes = Vec::new();
        for [x, y] in corners {
            let u = from[0] + x - corners[0][0];
            let v = from[1] + y - corners[0][1];
            bytes.extend([u, v].map(u16::to_le_bytes).as_flattened());
            bytes.extend(color.to_le_bytes());
            bytes.extend([x, y, 0, 0].map(u16::to_le_bytes).as_flattened());
        }
        let place = in_ram(self.vertices, bytes.len()).expect("it is in memory");
        self.memory.parts().write(place, &bytes);
        self.set(cmd::VERTEX_TYPE, 1 << 23 | 2 << 7 | 7 << 2 | 2);
        self.set(cmd::BASE, 8 << 16);
        self.set(cmd::VERTICES, self.vertices & 0xFF_FFFF);
        self.set(cmd::PRIMITIVE, 6 << 16 | 2);
        self.vertices += bytes.len() as u32;
    }

    /// Runs the commands up to here. The pass stays open, as if the list was not finished.
    /// Gives the time that it takes.
    fn run(&mut self) -> u64 {
        let commands = std::mem::take(&mut self.commands);
        let bytes: Vec<u8> = commands.iter().flat_map(|c| c.to_le_bytes()).collect();
        let place = in_ram(LIST, bytes.len()).expect("it is in memory");
        self.memory.parts().write(place, &bytes);
        let mut list = List {
            at: LIST,
            stall: LIST + bytes.len() as u32,
            ..List::default()
        };
        let (reason, time) = self.ge.run(&mut self.memory.parts(), &mut list);
        assert_eq!(reason, Stop::Stall);
        time
    }

    fn dot(&mut self, place: usize) -> u32 {
        self.ge.load(place % VRAM, 4)
    }
}

#[test]
fn a_clip_wider_than_the_picture_is_cut() {
    for helpers in [0, 2] {
        let mut desk = Desk::new(0, 64, helpers);
        desk.rectangle([0, 0], [[0, 0], [480, 20]], RED);
        desk.set(cmd::CLEAR, 0x701);
        desk.rectangle([0, 0], [[0, 0], [480, 10]], GREEN);
        desk.run();
        assert_eq!(desk.dot(4 * 64 * 10 - 4), GREEN);
        assert_eq!(desk.dot(4 * 64 * 20 - 4), RED);
        assert_eq!(desk.dot(4 * 64 * 20), 0);
    }
}

#[test]
fn blocks_larger_than_memory_do_no_harm() {
    let mut desk = Desk::new(0, 512, 0);
    for address in [0x0400_0000, 0x0880_0000] {
        desk.texture(address, 0x7FF, 9);
        desk.rectangle([0, 0], [[0, 0], [8, 8]], RED);
        desk.run();
    }
    // The largest vertices, and as many as there can be.
    desk.set(cmd::VERTEX_TYPE, 7 << 18 | 7 << 14 | 3 << 9 | 0x1FF);
    desk.set(cmd::PRIMITIVE, 3 << 16 | 0xFFFF);
    desk.set(cmd::BOX, 0xFFFF);
    desk.run();
    desk.ge.finish();
}

#[test]
fn a_picture_goes_on_at_the_start_of_memory() {
    let place = VRAM - 0x1000;
    let mut desk = Desk::new(place as u32, 512, 3);
    for i in 0..60 {
        let color = [RED, GREEN][i % 2];
        desk.rectangle([0, 0], [[0, 0], [480, 272]], color);
        desk.run();
        // Whoever reads has to wait for the drawing.
        assert_eq!(desk.dot(place + 4 * 512 * 200), color, "round {i}");
    }
}

#[test]
fn a_texture_may_reach_past_the_end_of_memory() {
    for (address, last) in [(0x0415_4000, 0x041F_FFFC), (0x09FF_0000, 0x09FF_FFFC)] {
        let mut desk = Desk::new(0x10_0000, 512, 0);
        for (at, color) in [(address, RED), (last, GREEN)] {
            if let Some(place) = in_ram(at, 4) {
                desk.memory.parts().write(place, &color.to_le_bytes());
            } else {
                desk.ge.store(at as usize % VRAM, 4, color);
            }
        }
        desk.texture(address, 512, 9);
        let last = (last - address) / 4;
        let last = [last % 512, last / 512].map(|place| place as u16);
        desk.rectangle([0, 0], [[0, 0], [1, 1]], 0);
        desk.rectangle(last, [[1, 0], [2, 1]], 0);
        desk.run();
        assert_eq!(desk.dot(0x10_0000), RED, "{address:x}");
        assert_eq!(desk.dot(0x10_0004), GREEN, "{address:x}");
    }
}

#[test]
fn a_picture_drawn_onto_itself_is_read_again_later() {
    for helpers in [0, 2] {
        let mut desk = Desk::new(0, 512, helpers);
        desk.rectangle([0, 0], [[0, 0], [8, 8]], RED);
        desk.texture(0x0400_0000, 512, 6);
        desk.rectangle([0, 0], [[16, 0], [24, 8]], 0);
        // Over what was read, in the same pass.
        desk.set(cmd::HAS_TEXTURE, 0);
        desk.rectangle([0, 0], [[0, 0], [8, 8]], GREEN);
        desk.run();
        desk.ge.end_pass();
        desk.set(cmd::HAS_TEXTURE, 1);
        desk.set(cmd::FRAME, 0x10_0000);
        desk.rectangle([0, 0], [[0, 0], [8, 8]], 0);
        desk.run();
        assert_eq!(desk.dot(4 * 16), RED);
        assert_eq!(desk.dot(0x10_0000), GREEN);
    }
}

#[test]
fn looking_at_the_picture_changes_nothing() {
    for looks in [false, true] {
        let mut desk = Desk::new(0, 512, 0);
        desk.ge.store(0, 4, RED);
        desk.texture(0x0400_0000, 512, 6);
        // One dot after the other, each from the one before.
        for i in 0..4 {
            desk.rectangle([i, 0], [[i + 1, 0], [i + 2, 1]], 0);
            desk.run();
            if looks {
                desk.ge.finish();
            }
        }
        for i in 0..5 {
            assert_eq!(desk.dot(4 * i), RED, "dot {i}, {looks}");
        }
    }
}

#[test]
fn a_copy_over_a_texture_is_seen() {
    let mut desk = Desk::new(0, 512, 0);
    let place = in_ram(0x0900_0000, 4).expect("it is in memory");
    desk.memory.parts().write(place, &RED.to_le_bytes());
    desk.ge.store(0x10_0000, 4, GREEN);
    desk.texture(0x0900_0000, 64, 6);
    desk.rectangle([0, 0], [[0, 0], [1, 1]], 0);
    for (command, value) in [
        (cmd::COPY_FROM, 0x10_0000),
        (cmd::COPY_FROM_STRIDE, 4 << 16 | 64),
        (cmd::COPY_TO, 0),
        (cmd::COPY_TO_STRIDE, 9 << 16 | 64),
        (cmd::COPY, 1),
    ] {
        desk.set(command, value);
    }
    desk.rectangle([0, 0], [[1, 0], [2, 1]], 0);
    desk.run();
    assert_eq!([desk.dot(0), desk.dot(4)], [RED, GREEN]);
}

/// A picture with 16 bits per dot in `format`, all of it with the word `first`.
fn small_desk(format: u32, first: u32) -> Desk {
    let mut desk = Desk::new(0, 512, 0);
    desk.set(cmd::FRAME_FORMAT, format);
    for column in 0..4 {
        desk.ge.store(2 * column, 2, first);
    }
    desk
}

#[test]
fn a_stencil_goes_up_and_down_by_what_its_format_can_hold() {
    // The change, the word before, and after one, two and three times.
    let cases = [
        (1, 4, 0x0000, [0x8000, 0x8000, 0x8000]),
        (1, 5, 0x8000, [0, 0, 0]),
        (2, 4, 0xD000, [0xE000, 0xF000, 0xF000]),
        (2, 5, 0x2000, [0x1000, 0, 0]),
        (2, 3, 0x5000, [0xA000, 0x5000, 0xA000]),
        (0, 4, 0x0000, [0, 0, 0]),
    ];
    for (format, change, first, after) in cases {
        let mut desk = small_desk(format, first);
        desk.set(cmd::TESTS_STENCIL, 1);
        desk.set(cmd::STENCIL_TEST, 0xFF << 16 | 1);
        desk.set(cmd::STENCIL_CHANGE, change << 16 | change << 8 | change);
        for expected in after {
            desk.rectangle([0, 0], [[0, 0], [4, 4]], 0);
            desk.run();
            assert_eq!(desk.ge.load(2, 2), expected, "{format} {change}");
        }
    }
}

#[test]
fn a_mask_that_splits_a_small_channel_leaves_what_memory_can_hold() {
    // Two drawings in one pass see the same as with a look at memory in between.
    let both = [false, true].map(|looks| {
        let mut desk = small_desk(2, 0x0246);
        desk.set(cmd::MASK, 0x04_04_04);
        desk.rectangle([0, 0], [[0, 0], [4, 4]], 0x00FB_FBFB);
        if looks {
            desk.run();
            desk.ge.finish();
        }
        // Adds what is there to itself.
        desk.set(cmd::MASK, 0);
        desk.set(cmd::BLENDS, 1);
        desk.set(cmd::BLEND, 10 << 4 | 10);
        desk.set(cmd::SOURCE_FACTOR, 0);
        desk.set(cmd::TARGET_FACTOR, 0x80_80_80);
        desk.rectangle([0, 0], [[0, 0], [4, 4]], 0);
        desk.run();
        desk.ge.load(2, 2)
    });
    assert_eq!(both[0], both[1]);
}

#[test]
fn textures_are_forgotten_without_anybody_who_looks() {
    let mut desk = Desk::new(0, 512, 0);
    desk.texture(0x0900_0000, 64, 6);
    desk.rectangle([0, 0], [[0, 0], [1, 1]], 0);
    desk.run();
    assert_eq!(desk.ge.textures.len(), 1);
    for _ in 0..2 * PATIENCE {
        desk.ge.next_picture();
    }
    assert!(desk.ge.textures.is_empty());
}

impl Desk {
    /// Numbers of 24 bits for a matrix, or for commands that follow each other.
    fn numbers(&mut self, commands: impl Fn(usize) -> usize, values: &[f32]) {
        for (i, value) in values.iter().enumerate() {
            self.set(commands(i), value.to_bits() >> 8);
        }
    }

    /// A triangle in front of an eye that looks along -z. Its texture lies on it like the
    /// light of a projector.
    fn projected(&mut self, corners: [[f32; 3]; 3]) {
        self.numbers(
            |_| cmd::WORLD,
            &[1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.],
        );
        self.numbers(
            |_| cmd::VIEW,
            &[1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.],
        );
        let projection = [
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., -1.02, -1., 0., 0., -2.02, 0.,
        ];
        self.numbers(|_| cmd::PROJECTION, &projection);
        // The last row, with what is divided by, is not all the same.
        self.numbers(
            |_| cmd::TEXTURE,
            &[0.1, 0., 0., 0., 1., 0., 0., -0.1, -0.1, 0.5, 0.2, 0.3],
        );
        let view = [240., -136., 30000., 2048., 2048., 32000.];
        self.numbers(|i| cmd::VIEWPORT + i, &view);
        self.set(cmd::OFFSET_X, (2048 - 240) << 4);
        self.set(cmd::OFFSET_Y, (2048 - 136) << 4);
        self.set(cmd::CLAMPS_DEPTH, 1);
        self.set(cmd::TEXTURE_PLACES, 1);
        self.set(cmd::VERTEX_TYPE, 3 << 7);
        let bytes: Vec<u8> = corners
            .iter()
            .flatten()
            .flat_map(|n| n.to_le_bytes())
            .collect();
        let place = in_ram(self.vertices, bytes.len()).expect("it is in memory");
        self.memory.parts().write(place, &bytes);
        self.set(cmd::BASE, 8 << 16);
        self.set(cmd::VERTICES, self.vertices & 0xFF_FFFF);
        self.set(cmd::PRIMITIVE, 3 << 16 | 3);
        self.vertices += bytes.len() as u32;
    }
}

#[test]
fn a_projected_texture_stays_where_it_is_when_a_triangle_is_cut() {
    // On the floor, with all corners in front of the eye, and with one behind it.
    let pictures = [
        [[-5., -1., -3.], [5., -1., -3.], [0., -1., -30.]],
        [[-6., -1., 2.], [6., -1., 2.], [0., -1., -60.]],
    ]
    .map(|corners| {
        let mut desk = Desk::new(0, 512, 0);
        for i in 0..64_u32 {
            let place = in_ram(0x0900_0000 + 4 * i, 4).expect("it is in memory");
            let color = 0x0004_0201 * (i + 1);
            desk.memory.parts().write(place, &color.to_le_bytes());
        }
        desk.texture(0x0900_0000, 8, 3);
        desk.projected(corners);
        desk.run();
        desk.ge.finish();
        (0..480 * 272)
            .map(|i| desk.dot(4 * (i / 480 * 512 + i % 480)) & 0xFF_FFFF)
            .collect::<Vec<_>>()
    });
    let both = pictures[0].iter().zip(&pictures[1]);
    let both = both.filter(|(small, _)| **small != 0);
    let count = both.clone().count();
    // Where two texels meet, the last bits may decide.
    let others = both.filter(|(small, large)| small != large).count();
    assert!(count > 5000 && others * 100 < count, "{others} of {count}");
}

#[test]
fn lists_that_never_end_are_left_after_a_while() {
    let mut desk = Desk::new(0, 512, 2);
    let [mut loops, mut copies] = [Vec::new(), Vec::new()];
    // Many vertices, or the largest copies, and back to the start.
    for (command, value) in [
        (cmd::VERTEX_TYPE, 1 << 23 | 7 << 2 | 2),
        (cmd::BASE, 8 << 16),
        (cmd::VERTICES, 0x90_0000),
        (cmd::PRIMITIVE, 3 << 16 | 0xFFFF),
        (cmd::BOX, 0xFFFF),
        (cmd::JUMP, LIST & 0xFF_FFFF),
    ] {
        loops.push((command as u32) << 24 | value);
    }
    for (command, value) in [
        (cmd::BASE, 8 << 16),
        (cmd::COPY_SIZE, 0xF_FFFF),
        (cmd::COPY, 1),
        (cmd::JUMP, LIST & 0xFF_FFFF),
    ] {
        copies.push((command as u32) << 24 | value);
    }
    for commands in [loops, copies] {
        let bytes: Vec<u8> = commands.iter().flat_map(|c| c.to_le_bytes()).collect();
        let place = in_ram(LIST, bytes.len()).expect("it is in memory");
        desk.memory.parts().write(place, &bytes);
        let mut list = List {
            at: LIST,
            ..List::default()
        };
        let (reason, time) = desk.ge.run(&mut desk.memory.parts(), &mut list);
        assert_eq!(reason, Stop::Lost);
        assert!((MOST_TIME..2 * MOST_TIME).contains(&time));
    }
    desk.ge.finish();
}

#[test]
fn a_program_with_too_many_textures_loses_the_old_ones() {
    let mut desk = Desk::new(0, 512, 0);
    for i in 0..100 {
        desk.texture(0x0900_0000 + 4096 * i, 512, 9);
        desk.rectangle([0, 0], [[0, 0], [1, 1]], 0);
        desk.run();
        assert!(desk.ge.kept <= MOST_KEPT);
        assert!(desk.ge.textures.len() <= MOST_KEPT >> 18);
    }
}

#[test]
fn time_does_not_depend_on_what_is_known_already() {
    let mut desk = Desk::new(0, 512, 0);
    desk.run();
    let mut times = Vec::new();
    for _ in 0..3 {
        for i in 0..200 {
            desk.texture(0x0900_0000 + 4096 * (i % 150), 512, 9);
            desk.rectangle([0, 0], [[0, 0], [1, 1]], 0);
        }
        times.push(desk.run());
        assert!(!desk.ge.list_load.is_much());
        // Somebody looks at the picture, or not.
        if times.len() == 2 {
            desk.ge.finish();
        }
    }
    // Far more than the commands and vertices take.
    assert!(times[0] > 200 << 14, "{times:?}");
    assert!(times.iter().all(|time| *time == times[0]), "{times:?}");
}

impl Desk {
    /// Matrices that change nothing. The picture goes from -1 to 1 in both directions, and
    /// depth from 65535 to 0.
    fn simple(&mut self, projection: &[f32; 16]) {
        const SAME: [f32; 12] = [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.];
        for number in [cmd::WORLD_NUMBER, cmd::VIEW_NUMBER, cmd::PROJECTION_NUMBER] {
            self.set(number, 0);
        }
        self.numbers(|_| cmd::WORLD, &SAME);
        self.numbers(|_| cmd::VIEW, &SAME);
        self.numbers(|_| cmd::PROJECTION, projection);
        let view = [240., -136., -32767.5, 2048., 2048., 32767.5];
        self.numbers(|i| cmd::VIEWPORT + i, &view);
        self.numbers(|i| cmd::TEXTURE_SCALE + i, &[1., 1., 0., 0.]);
        self.set(cmd::OFFSET_X, (2048 - 240) << 4);
        self.set(cmd::OFFSET_Y, (2048 - 136) << 4);
        self.set(cmd::CLAMPS_DEPTH, 1);
        self.set(cmd::AMBIENT, 0xFF_FFFF);
        self.set(cmd::IS_SMOOTH, 1);
        self.set(cmd::BASE, 8 << 16);
    }

    fn write(&mut self, at: u32, bytes: &[u8]) {
        let place = in_ram(at, bytes.len()).expect("it is in memory");
        self.memory.parts().write(place, bytes);
    }

    /// Vertices of these numbers, for the next drawings.
    fn vertices(&mut self, kind: u32, numbers: &[f32]) {
        let bytes: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        let place = self.vertices;
        self.write(place, &bytes);
        self.set(cmd::VERTEX_TYPE, kind);
        self.set(cmd::VERTICES, self.vertices & 0xFF_FFFF);
        self.vertices += bytes.len() as u32;
    }

    /// The first and the last dot of a row that has a colour.
    fn span(&mut self, row: usize) -> Option<[usize; 2]> {
        self.ge.finish();
        let mut dots = (0..480).filter(|x| self.ge.load(4 * (row * 512 + x), 4) != 0);
        let first = dots.next()?;
        Some([first, dots.next_back().unwrap_or(first)])
    }
}

const SAME: [f32; 16] = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

/// Dots of our own programs on PPSSPP, with a tolerance of two.
fn assert_spans(got: Option<[usize; 2]>, expected: Option<[usize; 2]>, what: &str) {
    let is_near = match (got, expected) {
        (Some(got), Some(expected)) => got.iter().zip(expected).all(|(a, b)| a.abs_diff(b) < 3),
        (got, expected) => got == expected,
    };
    assert!(is_near, "{what}: {got:?} instead of {expected:?}");
}

#[test]
fn dots_outside_of_the_depth_range_are_not_drawn() {
    // Whether depth is clamped, the depth at the left and at the right, and what is drawn.
    let cases = [
        (true, [30000., 10000.], [20000, 40000], Some([24, 239])),
        (true, [30000., 50000.], [20000, 40000], Some([24, 239])),
        (true, [10000., 50000.], [20000, 40000], Some([132, 285])),
        (true, [50000., 60000.], [20000, 40000], None),
        (true, [30000., 70000.], [20000, 40000], Some([24, 131])),
        (true, [30000., -5000.], [20000, 40000], Some([24, 167])),
        (true, [30000., 30000.], [40000, 20000], None),
        (true, [-3000., -5000.], [0, 65535], None),
        (true, [30000., 70000.], [0, 65535], Some([24, 285])),
        (false, [30000., 10000.], [20000, 40000], Some([24, 239])),
        (false, [30000., 70000.], [0, 65535], None),
        (false, [30000., -5000.], [0, 65535], None),
    ];
    for (clamps, depths, range, expected) in cases {
        let mut desk = Desk::new(0, 512, 0);
        desk.simple(&SAME);
        desk.set(cmd::CLAMPS_DEPTH, clamps.into());
        desk.set(cmd::DEPTH_RANGE, range[0]);
        desk.set(cmd::DEPTH_RANGE + 1, range[1]);
        let [left, right] = depths.map(|depth: f32| (32767.5 - depth) / 32767.5);
        let corners = [-0.9, 0.5, left, -0.9, -0.5, left, 0.9, -0.5, right];
        desk.vertices(3 << 7, &corners);
        desk.set(cmd::PRIMITIVE, 3 << 16 | 3);
        desk.run();
        let what = format!("{clamps} {depths:?} {range:?}");
        assert_spans(desk.span(150), expected, &what);
    }
}

/// A grid of points that go over the picture, with waves.
fn waves(wide: usize, high: usize) -> Vec<f32> {
    let point = |i: usize| {
        let (u, v) = (i % wide, i / wide);
        let x = -0.8 + 1.6 * u as f32 / (wide - 1) as f32;
        let y = 0.8 - 1.6 * v as f32 / (high - 1) as f32;
        let wave = [0.0, 0.2, -0.1][u % 3];
        [x + if v % 3 == 1 { 0.15 } else { 0.0 }, y + wave, 0.0]
    };
    (0..wide * high).flat_map(point).collect()
}

#[test]
fn curved_surfaces_lie_where_they_should() {
    let cases = [
        (cmd::BEZIER, 4 | 4 << 8, 4 | 4 << 8, 4),
        (cmd::SPLINE, 7 | 5 << 8, 3 | 3 << 8, 7),
    ];
    for (command, points, pieces, wide) in cases {
        let mut desk = Desk::new(0, 512, 0);
        desk.simple(&SAME);
        desk.set(cmd::CURVE_PIECES, pieces);
        desk.vertices(3 << 7, &waves(wide, (points >> 8) as usize));
        desk.set(command, points);
        desk.run();
        // Bézier patches reach their first and last points, and splines do not.
        let top_left = desk.dot(4 * (28 * 512 + 49));
        assert_eq!(top_left != 0, command == cmd::BEZIER);
        let middle = desk.dot(4 * (136 * 512 + 240));
        assert_eq!(middle & 0xFF_FFFF, 0xFF_FFFF);
    }
    // Splines with open ends reach them, too.
    let mut desk = Desk::new(0, 512, 0);
    desk.simple(&SAME);
    desk.set(cmd::CURVE_PIECES, 3 | 3 << 8);
    desk.vertices(3 << 7, &waves(7, 5));
    desk.set(cmd::SPLINE, 7 | 5 << 8 | 15 << 16);
    desk.run();
    assert_ne!(desk.dot(4 * (30 * 512 + 49)), 0);
}

#[test]
fn curves_of_any_size_do_no_harm() {
    let mut desk = Desk::new(0, 512, 0);
    desk.simple(&SAME);
    desk.set(cmd::CURVE_PIECES, 0x7F7F);
    // All fields of a vertex, eight times, and indices.
    for kind in [
        3 << 7,
        7 << 18 | 7 << 14 | 3 << 9 | 0x1FF,
        2 << 11 | 1 << 23 | 0x1FF,
    ] {
        for points in [
            0,
            3 | 4 << 8,
            4 | 255 << 8,
            255 | 255 << 8,
            255 | 4 << 8 | 15 << 16,
        ] {
            for command in [cmd::BEZIER, cmd::SPLINE] {
                desk.set(cmd::VERTEX_TYPE, kind);
                desk.set(cmd::VERTICES, 0x90_0000);
                desk.set(cmd::INDICES, 0x91_0000);
                desk.set(command, points);
                desk.run();
            }
        }
    }
    desk.ge.finish();
}

#[test]
fn levels_of_textures_are_chosen_for_each_dot() {
    const AT: u32 = 0x0900_0000;
    const COLORS: [u32; 4] = [0xFF, 0xFF00, 0xFF_0000, 0xFF_00FF];
    // A floor that goes away from the eye: near dots show an earlier level.
    let floor = |mode: u32, slope: f32, filter: u32| {
        let mut desk = Desk::new(0, 512, 0);
        let mut projection = SAME;
        (projection[11], projection[15]) = (1.0, 0.0);
        desk.simple(&projection);
        desk.set(cmd::HAS_TEXTURE, 1);
        for (i, color) in COLORS.iter().enumerate() {
            let at = AT + 0x1_0000 * i as u32;
            let size = 64_usize >> i;
            let bytes: Vec<u8> = vec![*color; size * size]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect();
            desk.write(at, &bytes);
            desk.set(cmd::TEXTURE_AT + i, at & 0xFF_FFFF);
            desk.set(cmd::TEXTURE_STRIDE + i, at >> 8 & 0xF_0000 | size as u32);
            desk.set(cmd::TEXTURE_SIZE + i, (6 - i as u32) << 8 | (6 - i as u32));
        }
        desk.set(cmd::TEXTURE_FORMAT, 3);
        desk.set(cmd::TEXTURE_MODE, 3 << 16);
        desk.set(cmd::FUNCTION, 3);
        desk.set(cmd::FILTER, filter);
        desk.set(cmd::LEVEL, mode);
        desk.set(cmd::LEVEL_SLOPE, slope.to_bits() >> 8);
        let corners = [
            [0., 0., -0.9 * 12., 0.8 * 12., 12.],
            [0., 8., -0.9, -0.9, 1.],
            [8., 0., 0.9 * 12., 0.8 * 12., 12.],
            [8., 8., 0.9, -0.9, 1.],
        ];
        desk.vertices(3 << 7 | 3, corners.as_flattened());
        desk.set(cmd::PRIMITIVE, 4 << 16 | 4);
        desk.run();
        desk.ge.finish();
        [27, 60, 100, 115, 200, 215, 250].map(|row| {
            let color = desk.dot(4 * (row * 512 + 240)) & 0xFF_FFFF;
            COLORS.iter().position(|known| *known == color)
        })
    };
    let far = |levels: [usize; 7]| levels.map(Some);
    assert_eq!(floor(0, 0., 4), far([3, 3, 3, 2, 2, 1, 1]));
    assert_eq!(floor(2, 1., 4), far([3, 3, 3, 2, 2, 1, 1]));
    // Always the same, and none if the filter does not want any.
    assert_eq!(floor(1 | 0x20 << 16, 0., 4), far([2; 7]));
    assert_eq!(floor(2, 1., 0), far([0; 7]));
}

impl Desk {
    /// The red of a dot in the middle of the picture, for a light on a face that fills it.
    fn lit(&mut self, normal: [f32; 3]) -> u32 {
        let corner = |x: f32, y: f32| normal.into_iter().chain([x, y, 0.0]);
        let corners = [(-1., 1.), (1., 1.), (-1., -1.), (1., -1.)];
        let numbers: Vec<f32> = corners
            .into_iter()
            .flat_map(|(x, y)| corner(x, y))
            .collect();
        self.set(cmd::HAS_LIGHT, 1);
        self.set(cmd::LIGHT_ON, 1);
        self.vertices(3 << 7 | 3 << 5, &numbers);
        self.set(cmd::PRIMITIVE, 4 << 16 | 4);
        self.run();
        self.dot(4 * (136 * 512 + 240)) & 0xFF
    }
}

/// The numbers are those of our own programs on PPSSPP.
#[test]
fn lights_shine_as_strong_as_they_should() {
    let desk = |kind| {
        let mut desk = Desk::new(0, 512, 0);
        desk.simple(&SAME);
        desk.set(cmd::AMBIENT, 0);
        desk.set(cmd::LIGHT_TYPE, kind);
        desk.numbers(|i| cmd::LIGHT_PLACE + i, &[0., 0., 1.]);
        desk
    };
    let turned = |angle: f32| [angle.sin(), 0.0, angle.cos()];
    // The angle, the power, and the light.
    for (angle, power, expected) in [
        (0.217, 8., 207),
        (0.434, 8., 97),
        (0.651, 8., 27),
        (0.217, 30., 101),
        (0.651, 2., 151),
        (0.0, 30., 255),
    ] {
        let mut desk = desk(2);
        desk.set(cmd::DIFFUSE, 0xFF_FFFF);
        desk.set(cmd::LIGHT_COLOR + 1, 0xFF_FFFF);
        desk.numbers(|_| cmd::SHININESS, &[power]);
        assert_eq!(desk.lit(turned(angle)), expected, "{angle} {power}");
    }
    // The material, the light, and the product.
    for (material, light, expected) in [(192, 200, 150), (98, 77, 29), (22, 77, 6), (116, 200, 91)]
    {
        let mut desk = desk(0);
        desk.set(cmd::DIFFUSE, material);
        desk.set(cmd::LIGHT_COLOR + 1, light);
        assert_eq!(desk.lit([0., 0., 1.]), expected, "{material} {light}");
    }
}

#[test]
fn the_eye_turns_with_the_view_and_spots_have_a_direction() {
    let set_up = || {
        let mut desk = Desk::new(0, 512, 0);
        desk.simple(&SAME);
        desk.set(cmd::AMBIENT, 0);
        desk
    };
    for (angle, expected) in [
        (-1.0_f32, 14),
        (-0.5, 87),
        (0.0, 217),
        (0.5, 227),
        (1.0, 101),
    ] {
        let mut desk = set_up();
        let (cos, sin) = (angle.cos(), angle.sin());
        desk.set(cmd::VIEW_NUMBER, 0);
        let view = [cos, 0., -sin, 0., 1., 0., sin, 0., cos, 0., 0., 0.];
        desk.numbers(|_| cmd::VIEW, &view);
        desk.set(cmd::LIGHT_TYPE, 1);
        desk.set(cmd::SPECULAR, 0xFF_FFFF);
        desk.set(cmd::LIGHT_COLOR + 2, 0xFF_FFFF);
        desk.numbers(|_| cmd::SHININESS, &[10.]);
        desk.numbers(|i| cmd::LIGHT_PLACE + i, &[0.3, 0.2, 1.]);
        assert_eq!(desk.lit([0., 0., 1.]), expected, "{angle}");
    }
    // The way from the thing to the light, and no light if it is turned round.
    for (way, expected) in [(1.0, 255), (-1.0, 0)] {
        let mut desk = set_up();
        desk.set(cmd::AMBIENT, 0xFF_FFFF);
        desk.set(cmd::LIGHT_TYPE, 2 << 8);
        desk.set(cmd::LIGHT_COLOR, 0xFF_FFFF);
        desk.numbers(|i| cmd::LIGHT_FADING + i, &[1., 0., 0.]);
        desk.numbers(|i| cmd::LIGHT_PLACE + i, &[0., 0., 1000.]);
        desk.numbers(|i| cmd::LIGHT_DIRECTION + i, &[0., 0., way]);
        assert_eq!(desk.lit([0., 0., 1.]), expected, "{way}");
    }
}

#[test]
fn places_are_cut_towards_the_middle() {
    // The left and the right side in dots, and the dots that are drawn (on PPSSPP, too).
    for (sides, expected) in [
        ([9.51, 100.0], [10, 99]),
        ([9.49, 100.0], [9, 99]),
        ([300.0, 400.55], [300, 399]),
        ([300.0, 400.57], [300, 400]),
    ] {
        let mut desk = Desk::new(0, 512, 0);
        desk.simple(&SAME);
        let [left, right] = sides.map(|x: f32| (x - 240.0) / 240.0);
        let corners = [
            left, 0.5, 0., right, 0.5, 0., left, -0.5, 0., right, -0.5, 0.,
        ];
        desk.vertices(3 << 7, &corners);
        desk.set(cmd::PRIMITIVE, 4 << 16 | 4);
        desk.run();
        assert_eq!(desk.span(130), Some(expected), "{sides:?}");
    }
}
/// The time of a list must not depend on whether somebody has looked at the picture, or
/// saved a state, while the list waited.
#[test]
fn time_does_not_depend_on_who_has_looked() {
    let times = [false, true].map(|looks| {
        let mut desk = Desk::new(0, 512, 0);
        desk.texture(0x0410_0000, 512, 9);
        desk.rectangle([0, 0], [[0, 0], [480, 272]], 0);
        desk.run();
        if looks {
            desk.ge.finish();
        }
        // The same picture, but only its first rows. The vertices are in its lower part, which only
        // the drawing before has touched.
        desk.set(cmd::CLIP_TO, 15 << 10 | 479);
        desk.rectangle([0, 0], [[0, 0], [1, 1]], 0);
        desk.set(cmd::BASE, 4 << 16);
        desk.set(cmd::VERTICES, 4 * 512 * 200);
        desk.set(cmd::PRIMITIVE, 6 << 16 | 2);
        desk.run()
    });
    assert_eq!(times[0], times[1]);
}

/// Numbers near the end of the range. Without the limit, this fails with overflow checks.
#[test]
fn places_far_away_do_not_overflow() {
    let mut desk = Desk::new(0, 512, 0);
    desk.simple(&[
        1e30, 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1e38,
    ]);
    // 1e30 * 1e10 is infinite, 1e30 / 1e38 * 1e10 is 100.
    desk.numbers(|i| cmd::VIEWPORT + i, &[1e10, -136., 0., 2048., 2048., 0.]);
    let corners = [1., 0., 0., -1., 1., 0., 1., 1., 0.];
    desk.vertices(3 << 7, &corners);
    desk.set(cmd::PRIMITIVE, 3 << 16 | 3);
    desk.run();
    desk.ge.finish();
}

#[test]
fn lists_can_be_in_video_memory() {
    for helpers in [0, 2] {
        let mut desk = Desk::new(0, 64, helpers);
        desk.rectangle([0, 0], [[0, 0], [16, 16]], GREEN);
        // The commands of this list go there, and are called with a signal.
        let place = 0x0010_0000;
        let mut commands = std::mem::take(&mut desk.commands);
        commands.extend([0x0E12_0000, 0x0C00_0000]);
        let bytes: Vec<u8> = commands.iter().flat_map(|c| c.to_le_bytes()).collect();
        desk.ge.write(place, &bytes);
        desk.commands = vec![0x0E11_0410, 0x0C00_0000];
        desk.run();
        assert_eq!(desk.dot(0), GREEN);
        desk.ge.finish();
    }
}

/// Most drawings have a loop of their own, which knows what they do not have. A logic operation
/// that only copies changes nothing, but takes the loop for everything.
#[test]
fn usual_drawings_look_as_with_the_loop_for_everything() {
    // By alpha, light, the same with less than all of what is there, and a difference.
    let blends = [
        None,
        Some((0x32, 0)),
        Some((0xA2, 0xFF_FFFF)),
        Some((0xA2, 0x80_FF40)),
        Some((0x232, 0)),
    ];
    let texture = 0x0415_0000;
    for (is_textured, filter) in [(false, 0), (true, 0), (true, 0x101)] {
        for blend in blends {
            let picture = |goes_the_long_way: bool| {
                let mut desk = Desk::new(0, 64, 0);
                for i in 0..64 * 64 {
                    let word = (i as u32).wrapping_mul(0x9E37_79B9);
                    desk.ge.store(texture as usize % VRAM + 4 * i, 4, word);
                }
                desk.rectangle([0, 0], [[0, 0], [64, 40]], 0x8040_C020);
                if is_textured {
                    desk.texture(texture, 64, 6);
                    desk.set(cmd::FUNCTION, 1 << 8);
                    desk.set(cmd::FILTER, filter);
                }
                if let Some((how, fixed)) = blend {
                    desk.set(cmd::BLENDS, 1);
                    desk.set(cmd::BLEND, how);
                    desk.set(cmd::TARGET_FACTOR, fixed);
                }
                desk.set(cmd::HAS_LOGIC, goes_the_long_way.into());
                desk.set(cmd::LOGIC, 3);
                desk.rectangle([3, 5], [[1, 2], [62, 38]], 0x90FF_80C0);
                desk.run();
                (0..64 * 40).map(|i| desk.dot(4 * i)).collect::<Vec<_>>()
            };
            let (own, any) = (picture(false), picture(true));
            assert!(own == any, "{is_textured} {filter:x} {blend:x?}");
            assert!(own.iter().any(|dot| *dot != own[0]));
        }
    }
}
