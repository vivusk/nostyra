//! For tests: gives the graphics chip lists as programs do, and tells which colours come out.

use crate::pvr::{reg, Pvr};

const REGIONS: u32 = 0x10_0000;
const LISTS: u32 = 0x18_0000;
const DATA: u32 = 0x20_0000;
const PICTURE: u32 = 0x40_0000;
const ROW: u32 = 1280;
const WIDE: u32 = 4;
const HIGH: u32 = 2;

pub const OPAQUE: u32 = 0;
pub const OPAQUE_VOLUMES: u32 = 1;
pub const TRANSLUCENT: u32 = 2;
pub const TRANSLUCENT_VOLUMES: u32 = 3;
pub const PUNCH_THROUGH: u32 = 4;

/// The control word's bits: volumes matter, and there are two sets of colours.
pub const SHADED: u32 = 0x80;
pub const TWICE: u32 = 0x40;
/// Colours replace what is there, or are put over it by their alpha.
pub const SOLID: u32 = 1 << 29 | 2 << 22 | 1 << 20;
pub const GLASS: u32 = 4 << 29 | 5 << 26 | 2 << 22 | 1 << 20;
/// Half as bright, for the whole picture.
pub const HALF: u32 = 1 << 8 | 0x80;

pub const ADD: u32 = 1;
pub const TAKE_AWAY: u32 = 2;

pub type Rect = [f32; 4];
pub const ALL: Rect = [0.0, 0.0, 128.0, 64.0];

#[derive(Default)]
pub struct Lists {
    pub blocks: [Vec<[u32; 8]>; 5],
    /// Volumes matter for the background.
    pub has_shaded_back: bool,
    /// The program itself has sorted what is translucent.
    pub is_sorted: bool,
    /// Words for video memory, and where they go.
    pub textures: Vec<(u32, Vec<u32>)>,
}

impl Lists {
    pub fn strip(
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

    pub fn flat(&mut self, list: u32, control: u32, z: f32, color: u32) {
        let mode = if list == TRANSLUCENT { GLASS } else { SOLID };
        self.strip(list, control, [mode; 2], ALL, z, [color; 2]);
    }

    /// A rectangle with a texture. `mode` and `texture` are the words for the chip, `places` the
    /// parts of the texture that belong to the corners; then the colour and what is added to it.
    pub fn textured(
        &mut self,
        list: u32,
        [mode, texture]: [u32; 2],
        [left, top, right, bottom]: Rect,
        z: f32,
        places: [[f32; 2]; 4],
        colors: [u32; 2],
    ) {
        let blocks = &mut self.blocks[list as usize];
        blocks.push([0x8080_000C | list << 24, 6 << 29, mode, texture, 0, 0, 0, 0]);
        for i in 0..4 {
            let (x, y) = ([left, right][i & 1], [top, bottom][i >> 1]);
            let [u, v] = places[i];
            let [x, y, z, u, v] = [x, y, z, u, v].map(f32::to_bits);
            let end = u32::from(i == 3) << 28;
            blocks.push([7 << 29 | end, x, y, z, u, v, colors[0], colors[1]]);
        }
    }

    /// One side of a volume; `effect` is 0 if others follow.
    pub fn side(&mut self, list: u32, corners: [[f32; 2]; 3], z: f32, effect: u32) {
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
    pub fn volume(
        &mut self,
        list: u32,
        [left, top, right, bottom]: Rect,
        depths: &[f32],
        effect: u32,
    ) {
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
    pub fn draw(&self, shadow: u32) -> [u32; 8] {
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
        for (at, words) in &self.textures {
            for (at, word) in (*at..).step_by(4).zip(words) {
                pvr.vram.write(at, 4, *word);
            }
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

/// The colour of the background.
pub const LIGHT: u32 = 0xFFC0_8040;

/// A texture that fits in so often, across and down.
pub fn fit([wide, high]: [f32; 2]) -> [[f32; 2]; 4] {
    [[0.0, 0.0], [wide, 0.0], [0.0, high], [wide, high]]
}
