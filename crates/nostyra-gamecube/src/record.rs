//! Turns the state of the graphics processor into work for the GPU.

use std::collections::HashMap;
use std::sync::Arc;

use crate::gx::Gx;
use crate::model::graphics_place;
use crate::peek::{Answers, Peek, MOST};
use crate::scene::{
    Copy, Draw, PixelBlock, Raster, Scene, ShaderKey, TextureData, TextureId, VertexBlock, Work,
    EFB_HEIGHT, EFB_WIDTH, PIXEL_ROWS, VERTEX_HEAD, VERTEX_ROWS,
};
use crate::shader::rows;
use crate::texture;
use crate::vertex::{triangles, Decoder};
use crate::wide::{self, corners, CORNER};
use nostyra_core_kit::state_codec::StateCodec;

struct Known {
    id: u32,
    hash: u64,
    checked: u32,
}

/// What stays from draw to draw.
#[derive(Default)]
pub struct Recorder {
    pub scene: Scene,
    /// Without a renderer nothing is recorded.
    pub on: bool,
    /// See `Model::is_complete`.
    pub(crate) complete: bool,
    textures: HashMap<[u32; 5], Known>,
    next_texture: u32,
    /// Copies out of the frame buffer: the first bytes at the place, to notice when the
    /// game writes something else there.
    copies: HashMap<u32, u64>,
    copy_number: u64,
    /// Goes up when textures may have changed in memory.
    pub epoch: u32,
    pub changed_vertex: bool,
    pub changed_pixel: bool,
    palettes: Vec<u8>,
    ready: Option<Draw>,
    /// One for each vertex format.
    decoders: [Decoder; 8],
    /// Looks of the processor at the frame buffer in this field, and what came of others.
    pub(crate) peeks: u32,
    pub answers: Answers,
    /// Operations on the bits of the picture that draws wanted, for a note about those that
    /// blending cannot do.
    pub(crate) operations: u16,
    /// The shape of the last draw, for the shader's key.
    shape: u32,
    /// From where to where the last copies for the television went, the newest first.
    pub(crate) television: [[u32; 2]; 4],
}

/// The texture memory where palettes are kept.
const PALETTE_BYTES: usize = 1024 * 512 + 0x1_0000;

impl Recorder {
    pub(crate) fn peek(&mut self, peek: Peek) {
        if self.peeks < MOST as u32 {
            self.peeks += 1;
            self.scene.work.push(Work::Peek(peek));
            self.ready = None;
        }
    }

    /// Whether a copy of the frame buffer went to this place.
    pub(crate) fn went_to_television(&self, at: u32) -> bool {
        let mut places = self.television.iter();
        places.any(|&[from, to]| (from..to).contains(&at))
    }

    fn goes_to_television(&mut self, from: u32, to: u32) {
        let places = &mut self.television;
        let old = places.iter().position(|place| place[0] == from);
        places[..=old.unwrap_or(3)].rotate_right(1);
        places[0] = [from, to];
    }

    pub fn copies_known(&self) -> u32 {
        self.copies.len() as u32
    }

    /// Where copies of the frame buffer went that may still be used as textures.
    pub fn copy_places(&self) -> Vec<u32> {
        let mut places: Vec<u32> = self.copies.keys().copied().collect();
        places.sort_unstable();
        places
    }

    /// Saves or loads what the next draws build on; `copies` is how many copies the state
    /// has.
    pub fn sync(&mut self, codec: &mut StateCodec<'_>, copies: u32) {
        codec.item(&mut self.copy_number);
        for place in self.television.iter_mut().flatten() {
            codec.item(place);
        }
        self.palettes.resize(PALETTE_BYTES, 0);
        codec.bytes(&mut self.palettes);
        let mut list: Vec<(u32, u64)> = self.copies.drain().collect();
        list.sort_unstable();
        list.resize(copies as usize, (0, 0));
        for (at, mark) in &mut list {
            codec.item(at);
            codec.item(mark);
        }
        self.copies = list.into_iter().collect();
        if codec.is_loading() {
            self.scene = Scene::default();
        }
        self.ready = None;
        self.epoch += 1;
        self.changed_vertex = true;
        self.changed_pixel = true;
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash = 0x9E37_79B9_7F4A_7C15u64 ^ bytes.len() as u64;
    let (chunks, rest) = bytes.as_chunks::<8>();
    for chunk in chunks {
        let word = u64::from_le_bytes(*chunk);
        hash = (hash ^ word)
            .wrapping_mul(0x2545_F491_4F6C_DD1D)
            .rotate_left(29);
    }
    for &byte in rest {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3);
    }
    hash ^ hash >> 32
}

/// The console's floating-point numbers with 11 bits after the point.
fn fog_number(bits: u32) -> f32 {
    f32::from_bits((bits >> 19 & 1) << 31 | (bits >> 11 & 0xFF) << 23 | (bits & 0x7FF) << 12)
}

fn signed11(value: u32) -> f32 {
    (((value & 0x7FF) << 21) as i32 >> 21) as f32
}

impl Gx {
    fn number(&self, at: usize) -> f32 {
        f32::from_bits(self.xf[at])
    }

    fn colour(&self, at: usize) -> [f32; 4] {
        self.xf[at].to_be_bytes().map(|b| f32::from(b) / 255.0)
    }

    fn vertex_block(&self) -> VertexBlock {
        let mut block = [[0.0; 4]; VERTEX_ROWS];
        for (i, row) in block.iter_mut().take(64).enumerate() {
            *row = std::array::from_fn(|j| self.number(i * 4 + j));
        }
        for i in 0..32 {
            let part = |j| self.number(0x400 + i * 3 + j);
            block[rows::NORMALS + i] = [part(0), part(1), part(2), 0.0];
        }
        for i in 0..64 {
            block[rows::POST + i] = std::array::from_fn(|j| self.number(0x500 + i * 4 + j));
        }
        for i in 0..8 {
            let (from, to) = (0x600 + i * 16, rows::LIGHTS + i * 5);
            block[to] = self.colour(from + 3);
            for part in 0..4 {
                let one = |j| self.number(from + 4 + part * 3 + j);
                block[to + 1 + part] = [one(0), one(1), one(2), 0.0];
            }
        }
        for i in 0..2 {
            block[rows::AMBIENT + i] = self.colour(0x100A + i);
            block[rows::MATERIAL + i] = self.colour(0x100C + i);
        }
        let n = |at| self.number(at);
        block[rows::PROJECTION] = [n(0x1020), n(0x1021), n(0x1022), n(0x1023)];
        block[rows::PROJECTION + 1] = [
            n(0x1024),
            n(0x1025),
            if self.xf[0x1026] & 1 != 0 { 1.0 } else { 0.0 },
            0.0,
        ];
        // From screen pixels to the target's -1 to 1.
        let shift = self.bp[0x59];
        let (left, top) = (
            (shift & 0x3FF) as f32 * 2.0,
            (shift >> 10 & 0x3FF) as f32 * 2.0,
        );
        let (w, h) = (EFB_WIDTH as f32 / 2.0, EFB_HEIGHT as f32 / 2.0);
        block[rows::VIEW] = [
            n(0x101A) / w,
            (n(0x101D) - left) / w - 1.0,
            -n(0x101B) / h,
            1.0 - (n(0x101E) - top) / h,
        ];
        let depth = 16_777_216.0;
        block[rows::VIEW + 1] = [n(0x101C) / depth, n(0x101F) / depth, 0.0, 0.0];
        block
    }

    fn map_register(&self, base: usize, map: usize) -> u32 {
        self.bp[base + map % 4 + if map >= 4 { 0x20 } else { 0 }]
    }

    fn pixel_block(&self) -> PixelBlock {
        let mut block = [[0.0; 4]; PIXEL_ROWS];
        // The registers, then the constants.
        block[rows::REGISTERS..][..8].copy_from_slice(&self.tev);
        for i in 0..8 {
            let (s, t) = (self.bp[0x30 + 2 * i], self.bp[0x31 + 2 * i]);
            let size = self.map_register(0x88, i);
            block[rows::SIZES + i] = [
                ((s & 0xFFFF) + 1) as f32,
                ((t & 0xFFFF) + 1) as f32,
                1.0 / ((size & 0x3FF) + 1) as f32,
                1.0 / ((size >> 10 & 0x3FF) + 1) as f32,
            ];
            let bias = (self.map_register(0x80, i) >> 9) as i8;
            block[rows::BIAS + i / 4][i % 4] = f32::from(bias) / 32.0;
        }
        let alpha = self.bp[0xF3];
        block[rows::ALPHA] = [
            (alpha & 0xFF) as f32,
            (alpha >> 8 & 0xFF) as f32,
            (self.bp[0xF4] & 0xFF_FFFF) as f32,
            0.0,
        ];
        let fog = self.bp[0xF2];
        let part = |shift: u32| (fog >> shift & 0xFF) as f32 / 255.0;
        let alpha = (self.bp[0x42] & 0xFF) as f32 / 255.0;
        block[rows::FOG_COLOUR] = [part(16), part(8), part(0), alpha];
        block[rows::FOG] = [
            fog_number(self.bp[0xEE]),
            (self.bp[0xEF] & 0xFF_FFFF) as f32,
            fog_number(self.bp[0xF1]),
            (1u32 << (self.bp[0xF0] & 31).min(24)) as f32,
        ];
        for i in 0..3 {
            let [a, b, c] = [0, 1, 2].map(|j| self.bp[6 + i * 3 + j]);
            let exponent = (a >> 22 & 3) | (b >> 22 & 3) << 2 | (c >> 22 & 3) << 4;
            let scale = 2f32.powi(exponent as i32 - 17) / 1024.0;
            let row = |shift: u32| [a, b, c].map(|v| signed11(v >> shift) * scale);
            let (top, bottom) = (row(0), row(11));
            let whole = 2f32.powi(exponent as i32 - 17);
            block[rows::INDIRECT + i * 2] = [top[0], top[1], top[2], whole];
            block[rows::INDIRECT + i * 2 + 1] = [bottom[0], bottom[1], bottom[2], whole];
        }
        for i in 0..4 {
            let scale = self.bp[0x25 + i / 2] >> (8 * (i % 2));
            let part = |shift: u32| 1.0 / (1u32 << (scale >> shift & 15)) as f32;
            block[rows::INDIRECT_SCALE + i] = [part(0), part(4), 0.0, 0.0];
        }
        block
    }

    fn shader_key(&self) -> ShaderKey {
        let bp = &self.bp;
        let mode = bp[0];
        let coordinates = (mode & 15).min(8) as usize;
        let channels = (mode >> 4 & 7).min(2) as u8;
        let stages = (mode >> 10 & 15) as usize + 1;
        let indirect_stages = (mode >> 16 & 7).min(4) as u8;
        let low = self.cp[0x50];
        let first = |n: usize, used: usize, value: u32| if n < used { value } else { 0 };
        let mut constants: [u32; 8] = std::array::from_fn(|i| bp[0xF6 + i]);
        for (i, word) in constants.iter_mut().enumerate() {
            // Selections of stages that do not run.
            if i * 2 >= stages {
                *word &= 0xF;
            } else if i * 2 + 1 >= stages {
                *word &= 0x3FFF;
            }
        }
        ShaderKey {
            coordinates: coordinates as u8,
            channels,
            vertex_colours: u8::from(low >> 13 & 3 != 0) | u8::from(low >> 15 & 3 != 0) << 1,
            texgens: std::array::from_fn(|i| first(i, coordinates, self.xf[0x1040 + i])),
            post: std::array::from_fn(|i| {
                first(i, coordinates, self.xf[0x1050 + i]) * (self.xf[0x1012] & 1)
            }),
            dual: self.xf[0x1012] & 1 != 0,
            lighting: std::array::from_fn(|i| {
                first(i % 2, channels as usize, self.xf[0x100E + i] & 0x7FFF)
            }),
            stages: stages as u8,
            indirect_stages,
            orders: std::array::from_fn(|i| first(i * 2, stages, bp[0x28 + i] & 0x3F_F3FF)),
            colour_env: std::array::from_fn(|i| first(i, stages, bp[0xC0 + 2 * i])),
            alpha_env: std::array::from_fn(|i| first(i, stages, bp[0xC1 + 2 * i])),
            constants,
            indirect: std::array::from_fn(|i| {
                if indirect_stages == 0 {
                    0
                } else {
                    first(i, stages, bp[0x10 + i])
                }
            }),
            indirect_orders: if indirect_stages == 0 { 0 } else { bp[0x27] },
            alpha_test: bp[0xF3] & 0xFF_0000,
            fog: if bp[0xF1] >> 21 & 7 == 0 {
                0
            } else {
                bp[0xF1] & 0xF0_0000
            },
            depth_texture: bp[0xF5] & 15,
            fixed_alpha: false,
            wide: self.recorder.shape,
        }
    }

    fn scissor(&self) -> [u32; 4] {
        let (first, last, shift) = (self.bp[0x20], self.bp[0x21], self.bp[0x59]);
        let edge = |word: u32, at: u32, shift_at: u32, more: i32, most: u32| {
            let value = (word >> at & 0x7FF) as i32 - (shift >> shift_at & 0x3FF) as i32 * 2;
            (value + more).clamp(0, most as i32) as u32
        };
        let (x0, y0) = (
            edge(first, 12, 0, 0, EFB_WIDTH),
            edge(first, 0, 10, 0, EFB_HEIGHT),
        );
        let (x1, y1) = (
            edge(last, 12, 0, 1, EFB_WIDTH),
            edge(last, 0, 10, 1, EFB_HEIGHT),
        );
        [x0, y0, x1.max(x0) - x0, y1.max(y0) - y0]
    }

    /// The textures that the shader asks for.
    fn bind_textures(&mut self, key: &ShaderKey, ram: &[u8]) -> ([TextureId; 8], [u32; 8]) {
        let mut used = 0u32;
        for i in 0..key.stages as usize {
            let order = key.orders[i / 2] >> (12 * (i % 2));
            if order >> 6 & 1 != 0 {
                used |= 1 << (order & 7);
            }
        }
        for i in 0..key.indirect_stages {
            used |= 1 << (key.indirect_orders >> (6 * i) & 7);
        }
        let mut textures = [TextureId::None; 8];
        let mut samplers = [0; 8];
        for map in (0..8).filter(|m| used >> m & 1 != 0) {
            textures[map] = self.texture(map, ram);
            samplers[map] = self.map_register(0x80, map) & 0xFF;
        }
        (textures, samplers)
    }

    fn texture(&mut self, map: usize, ram: &[u8]) -> TextureId {
        let size = self.map_register(0x88, map);
        let (width, height) = (
            (size & 0x3FF) as usize + 1,
            (size >> 10 & 0x3FF) as usize + 1,
        );
        let format = size >> 20 & 15;
        let at = (self.map_register(0x94, map) & 0xFF_FFFF) << 5;
        let mode = self.map_register(0x80, map);
        let lod = self.map_register(0x84, map);
        let palette = if texture::has_palette(format) {
            self.map_register(0x98, map) & 0xFFF
        } else {
            0
        };
        let from = graphics_place(ram, at);
        if let Some(&mark) = self.recorder.copies.get(&at) {
            if ram.get(from..from + 32).map(hash_bytes) == Some(mark) {
                return TextureId::Copy(at);
            }
            self.recorder.copies.remove(&at);
        }
        let levels = if mode >> 5 & 3 != 0 {
            let most = (width.max(height).ilog2() + 1) as usize;
            ((lod >> 8 & 0xFF) as usize).div_ceil(16).min(most - 1) + 1
        } else {
            1
        };
        let dimensions = |level: usize| ((width >> level).max(1), (height >> level).max(1));
        let bytes: usize = (0..levels)
            .map(|l| texture::level_bytes(format, dimensions(l).0, dimensions(l).1))
            .sum();
        let palette_at = (palette as usize & 0x3FF) << 9;
        let place = [at, size, palette, levels as u32, 0];
        let epoch = self.recorder.epoch;
        if let Some(known) = self.recorder.textures.get(&place) {
            if known.checked == epoch {
                return TextureId::Memory(known.id);
            }
        }
        let Some(data) = ram.get(from..from + bytes) else {
            return TextureId::None;
        };
        let palettes = &self.recorder.palettes;
        let entries = match format {
            8 => 32,
            9 => 512,
            10 => 0x8000,
            _ => 0,
        };
        let colours = palettes
            .get(palette_at..(palette_at + entries).min(palettes.len()))
            .unwrap_or(&[]);
        let hash = hash_bytes(data) ^ hash_bytes(colours).rotate_left(7);
        if let Some(known) = self.recorder.textures.get_mut(&place) {
            if known.hash == hash {
                known.checked = epoch;
                return TextureId::Memory(known.id);
            }
        }
        let mut offset = 0;
        let pictures = (0..levels)
            .map(|level| {
                let (w, h) = dimensions(level);
                let picture =
                    texture::decode(&data[offset..], format, w, h, (colours, palette >> 10));
                offset += texture::level_bytes(format, w, h);
                picture
            })
            .collect();
        // Another picture is another texture: draws before this one keep theirs.
        self.recorder.next_texture += 1;
        let id = self.recorder.next_texture;
        let old = self.recorder.textures.insert(
            place,
            Known {
                id,
                hash,
                checked: epoch,
            },
        );
        let dropped = &mut self.recorder.scene.dropped;
        dropped.extend(old.map(|known| known.id));
        self.recorder.scene.textures.push(TextureData {
            id,
            width: width as u32,
            height: height as u32,
            levels: pictures,
        });
        TextureId::Memory(id)
    }

    /// A draw of the stream.
    pub fn draw(&mut self, kind: u8, format: usize, count: usize, data: &[u8], ram: &[u8]) {
        if !self.recorder.on || count == 0 {
            return;
        }
        let coordinates = (self.bp[0] & 15).min(8) as usize;
        let descriptors = self.cp[0x50] >> 13 & 15;
        let shape = wide::shape(kind, |i| self.bp[0x30 + 2 * i]);
        let same = self.recorder.ready.is_some()
            && !self.recorder.changed_vertex
            && !self.recorder.changed_pixel
            && self.recorder.scene.work.last().is_some()
            && self.recorder.shape == shape
            && self.last_descriptors == descriptors;
        if !same {
            self.last_descriptors = descriptors;
            self.recorder.shape = shape;
            self.new_batch(ram);
        }
        let recorder = &mut self.recorder;
        let decoder = &mut recorder.decoders[format & 7];
        decoder.prepare(&self.cp, format & 7);
        let scene = &mut recorder.scene;
        let Some(Work::Draw(draw)) = scene.work.last_mut() else {
            return;
        };
        let stride = VERTEX_HEAD + 8 * coordinates + if shape == 0 { 0 } else { CORNER };
        let base = ((scene.vertices.len() - draw.vertices_at as usize) / stride) as u32;
        let indices = &mut scene.indices;
        if shape == 0 {
            triangles(kind, count as u32, base, indices);
            decoder.decode(&self.cp, ram, data, count, coordinates, &mut scene.vertices);
        } else {
            let mut own = Vec::new();
            decoder.decode(&self.cp, ram, data, count, coordinates, &mut own);
            let widths = self.bp[0x22];
            let out = &mut scene.vertices;
            corners(kind, widths, &own, coordinates, base, out, indices);
        }
        draw.indices = scene.indices.len() as u32 - draw.first_index;
    }

    fn raster(&self) -> Raster {
        let bp = &self.bp;
        Raster {
            blend: bp[0x41] & 0xFFFB,
            depth: bp[0x40] & 0x1F,
            // Lines and points have no back.
            cull: if self.recorder.shape == 0 {
                bp[0] >> 14 & 3
            } else {
                0
            },
            alpha: bp[0x43] & 7 == 1,
            logic: self.recorder.complete,
        }
    }

    /// Whether the frame buffer gets a constant instead of the shader's alpha.
    fn has_fixed_alpha(&self, raster: &Raster) -> bool {
        self.recorder.complete
            && self.bp[0x42] >> 8 & 1 != 0
            && raster.alpha
            && raster.blend & Raster::WRITES_ALPHA != 0
    }

    fn new_batch(&mut self, ram: &[u8]) {
        let vertex_changed =
            self.recorder.changed_vertex || self.recorder.scene.vertex_blocks.is_empty();
        let pixel_changed =
            self.recorder.changed_pixel || self.recorder.scene.pixel_blocks.is_empty();
        if vertex_changed {
            let block = self.vertex_block();
            self.recorder.scene.vertex_blocks.push(block);
        }
        if pixel_changed {
            let block = self.pixel_block();
            self.recorder.scene.pixel_blocks.push(block);
        }
        self.recorder.changed_vertex = false;
        self.recorder.changed_pixel = false;
        let mut raster = self.raster();
        if let Some(operation) = raster.operation() {
            self.recorder.operations |= 1 << operation;
        }
        let fixed = self.has_fixed_alpha(&raster);
        // With blending the colour needs the shader's alpha.
        let alpha_after = fixed && raster.blend & (Raster::BLENDS | Raster::SUBTRACTS) != 0;
        if alpha_after {
            raster.blend &= !Raster::WRITES_ALPHA;
        }
        let key = ShaderKey {
            fixed_alpha: fixed && !alpha_after,
            ..self.shader_key()
        };
        let shader = match &self.recorder.ready {
            Some(ready) if *ready.shader == key => ready.shader.clone(),
            _ => Arc::new(key),
        };
        let (textures, samplers) = self.bind_textures(&shader, ram);
        let scissor = self.scissor();
        let scene = &mut self.recorder.scene;
        let draw = Draw {
            shader,
            raster,
            vertex_block: scene.vertex_blocks.len() as u32 - 1,
            pixel_block: scene.pixel_blocks.len() as u32 - 1,
            textures,
            samplers,
            scissor,
            first_index: scene.indices.len() as u32,
            indices: 0,
            vertices_at: scene.vertices.len() as u32,
            alpha_after,
        };
        self.recorder.ready = Some(draw.clone());
        scene.work.push(Work::Draw(draw));
    }

    /// Copies a part of the frame buffer to a texture or to the television's picture.
    pub fn copy_frame(&mut self, control: u32, ram: &mut [u8]) {
        if !self.recorder.on {
            return;
        }
        let bp = &self.bp;
        let (from, size) = (bp[0x49], bp[0x4A]);
        let clear = (control >> 11 & 1 != 0).then(|| {
            let part = |word: u32, shift: u32| (word >> shift & 0xFF) as f32 / 255.0;
            (
                [
                    part(bp[0x4F], 0),
                    part(bp[0x50], 8),
                    part(bp[0x50], 0),
                    part(bp[0x4F], 8),
                ],
                (bp[0x51] & 0xFF_FFFF) as f32 / 16_777_216.0,
            )
        });
        let to = (bp[0x4B] & 0xFF_FFFF) << 5;
        let show = control >> 14 & 1 != 0;
        if show {
            // The lines may be stretched to twice as many.
            let bytes = (bp[0x4D] & 0x3FF) << 5;
            let end = to + bytes * ((size >> 10 & 0x3FF) + 1) * 2;
            self.recorder.goes_to_television(to, end.max(to + 32));
        }
        let four = control >> 3 & 15;
        let copy = Copy {
            source: [
                from & 0x3FF,
                from >> 10 & 0x3FF,
                (size & 0x3FF) + 1,
                (size >> 10 & 0x3FF) + 1,
            ],
            to,
            half: control >> 9 & 1 != 0,
            format: four >> 1 | (four & 1) << 3,
            intensity: control >> 15 & 1 != 0,
            from_depth: bp[0x43] & 7 == 3,
            alpha: if self.recorder.complete {
                bp[0x43] & 7 == 1
            } else {
                bp[0x41] >> 4 & 1 != 0
            },
            clear,
            clear_mask: [
                bp[0x41] >> 3 & 1 != 0,
                bp[0x41] >> 4 & 1 != 0,
                bp[0x40] >> 4 & 1 != 0,
            ],
            show,
        };
        self.recorder.scene.work.push(Work::Copy(copy));
        self.recorder.ready = None;
        if !show {
            // A mark in memory: if it is gone, the game has put another texture there.
            self.recorder.copy_number += 1;
            let at = graphics_place(ram, to);
            if let Some(place) = ram.get_mut(at..at + 32) {
                for (i, part) in place.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                    let mark =
                        hash_bytes(&(self.recorder.copy_number * 4 + i as u64).to_le_bytes());
                    part.copy_from_slice(&mark.to_be_bytes());
                }
                let mark = hash_bytes(place);
                self.recorder.copies.insert(to, mark);
            }
        }
    }

    /// Palettes go into the texture memory.
    pub fn load_palette(&mut self, ram: &[u8]) {
        let from = graphics_place(ram, (self.bp[0x64] & 0xFF_FFFF) << 5);
        let to = (self.bp[0x65] as usize & 0x3FF) << 9;
        let bytes = (self.bp[0x65] as usize >> 10 & 0x7FF) * 32;
        self.recorder.palettes.resize(PALETTE_BYTES, 0);
        if let (Some(data), Some(place)) = (
            ram.get(from..from + bytes),
            self.recorder.palettes.get_mut(to..to + bytes),
        ) {
            if place != data {
                place.copy_from_slice(data);
                self.recorder.epoch += 1;
            }
        }
    }

    /// The finished work so far.
    pub fn take_scene(&mut self) -> Scene {
        self.recorder.ready = None;
        self.recorder.epoch += 1;
        self.recorder.peeks = 0;
        let mut scene = std::mem::take(&mut self.recorder.scene);
        scene.complete();
        scene
    }
}
