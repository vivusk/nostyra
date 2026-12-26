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
    fn run(&mut self) {
        let commands = std::mem::take(&mut self.commands);
        let bytes: Vec<u8> = commands.iter().flat_map(|c| c.to_le_bytes()).collect();
        let place = in_ram(LIST, bytes.len()).expect("it is in memory");
        self.memory.parts().write(place, &bytes);
        let mut list = List {
            at: LIST,
            stall: LIST + bytes.len() as u32,
            ..List::default()
        };
        let (reason, _) = self.ge.run(&mut self.memory.parts(), &mut list);
        assert_eq!(reason, Stop::Stall);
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
