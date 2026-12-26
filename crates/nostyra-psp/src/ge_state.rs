//! What the commands of the graphics engine have set, as the threads that draw need it.

use nostyra_core_kit::StateCodec;

/// Commands, and at the same time the registers that they set. Each has 24 bits.
pub mod cmd {
    pub const VERTICES: usize = 0x01;
    pub const INDICES: usize = 0x02;
    pub const PRIMITIVE: usize = 0x04;
    pub const BEZIER: usize = 0x05;
    pub const SPLINE: usize = 0x06;
    pub const BOX: usize = 0x07;
    pub const JUMP: usize = 0x08;
    pub const JUMP_IF_HIDDEN: usize = 0x09;
    pub const CALL: usize = 0x0A;
    pub const RETURN: usize = 0x0B;
    pub const END: usize = 0x0C;
    pub const SIGNAL: usize = 0x0E;
    pub const FINISH: usize = 0x0F;
    pub const BASE: usize = 0x10;
    pub const VERTEX_TYPE: usize = 0x12;
    pub const OFFSET: usize = 0x13;
    pub const ORIGIN: usize = 0x14;
    pub const REGION_FROM: usize = 0x15;
    pub const REGION_TO: usize = 0x16;
    pub const HAS_LIGHT: usize = 0x17;
    /// Four.
    pub const LIGHT_ON: usize = 0x18;
    pub const CLAMPS_DEPTH: usize = 0x1C;
    pub const HIDES_BACKS: usize = 0x1D;
    pub const HAS_TEXTURE: usize = 0x1E;
    pub const HAS_FOG: usize = 0x1F;
    pub const DITHERS: usize = 0x20;
    pub const BLENDS: usize = 0x21;
    pub const TESTS_ALPHA: usize = 0x22;
    pub const TESTS_DEPTH: usize = 0x23;
    pub const TESTS_STENCIL: usize = 0x24;
    pub const TESTS_COLOR: usize = 0x27;
    pub const HAS_LOGIC: usize = 0x28;
    pub const BONE_NUMBER: usize = 0x2A;
    pub const BONE: usize = 0x2B;
    /// Eight.
    pub const MORPH_WEIGHT: usize = 0x2C;
    pub const CURVE_PIECES: usize = 0x36;
    pub const CURVE_PRIMITIVE: usize = 0x37;
    pub const CURVE_FACE: usize = 0x38;
    pub const WORLD_NUMBER: usize = 0x3A;
    pub const WORLD: usize = 0x3B;
    pub const VIEW_NUMBER: usize = 0x3C;
    pub const VIEW: usize = 0x3D;
    pub const PROJECTION_NUMBER: usize = 0x3E;
    pub const PROJECTION: usize = 0x3F;
    pub const TEXTURE_NUMBER: usize = 0x40;
    pub const TEXTURE: usize = 0x41;
    /// Three factors, then three places.
    pub const VIEWPORT: usize = 0x42;
    /// Two factors, then two offsets.
    pub const TEXTURE_SCALE: usize = 0x48;
    pub const OFFSET_X: usize = 0x4C;
    pub const OFFSET_Y: usize = 0x4D;
    pub const IS_SMOOTH: usize = 0x50;
    pub const TURNS_NORMALS: usize = 0x51;
    pub const FROM_VERTEX: usize = 0x53;
    pub const EMISSIVE: usize = 0x54;
    pub const AMBIENT: usize = 0x55;
    pub const DIFFUSE: usize = 0x56;
    pub const SPECULAR: usize = 0x57;
    pub const AMBIENT_ALPHA: usize = 0x58;
    pub const SHININESS: usize = 0x5B;
    pub const WORLD_AMBIENT: usize = 0x5C;
    pub const WORLD_ALPHA: usize = 0x5D;
    pub const SPECULAR_APART: usize = 0x5E;
    /// Four.
    pub const LIGHT_TYPE: usize = 0x5F;
    /// Three for each light.
    pub const LIGHT_PLACE: usize = 0x63;
    pub const LIGHT_DIRECTION: usize = 0x6F;
    pub const LIGHT_FADING: usize = 0x7B;
    /// Four.
    pub const SPOT_EXPONENT: usize = 0x87;
    pub const SPOT_LIMIT: usize = 0x8B;
    /// Ambient, diffuse and specular for each light.
    pub const LIGHT_COLOR: usize = 0x8F;
    pub const FACE: usize = 0x9B;
    pub const FRAME: usize = 0x9C;
    pub const FRAME_STRIDE: usize = 0x9D;
    pub const DEPTH: usize = 0x9E;
    pub const DEPTH_STRIDE: usize = 0x9F;
    /// Eight each.
    pub const TEXTURE_AT: usize = 0xA0;
    pub const TEXTURE_STRIDE: usize = 0xA8;
    pub const PALETTE: usize = 0xB0;
    pub const PALETTE_HIGH: usize = 0xB1;
    pub const COPY_FROM: usize = 0xB2;
    pub const COPY_FROM_STRIDE: usize = 0xB3;
    pub const COPY_TO: usize = 0xB4;
    pub const COPY_TO_STRIDE: usize = 0xB5;
    pub const TEXTURE_SIZE: usize = 0xB8;
    pub const TEXTURE_PLACES: usize = 0xC0;
    pub const SHINE_LIGHTS: usize = 0xC1;
    pub const TEXTURE_MODE: usize = 0xC2;
    pub const TEXTURE_FORMAT: usize = 0xC3;
    pub const LOAD_PALETTE: usize = 0xC4;
    pub const PALETTE_MODE: usize = 0xC5;
    pub const FILTER: usize = 0xC6;
    pub const WRAP: usize = 0xC7;
    pub const LEVEL: usize = 0xC8;
    pub const FUNCTION: usize = 0xC9;
    pub const TEXTURE_COLOR: usize = 0xCA;
    pub const FLUSH: usize = 0xCB;
    pub const SYNC: usize = 0xCC;
    pub const FOG_END: usize = 0xCD;
    pub const FOG_RANGE: usize = 0xCE;
    pub const FOG_COLOR: usize = 0xCF;
    pub const LEVEL_SLOPE: usize = 0xD0;
    pub const FRAME_FORMAT: usize = 0xD2;
    pub const CLEAR: usize = 0xD3;
    pub const CLIP_FROM: usize = 0xD4;
    pub const CLIP_TO: usize = 0xD5;
    /// The lowest one and the highest one.
    pub const DEPTH_RANGE: usize = 0xD6;
    pub const COLOR_TEST: usize = 0xD8;
    pub const COLOR_REFERENCE: usize = 0xD9;
    pub const COLOR_MASK: usize = 0xDA;
    pub const ALPHA_TEST: usize = 0xDB;
    pub const STENCIL_TEST: usize = 0xDC;
    pub const STENCIL_CHANGE: usize = 0xDD;
    pub const DEPTH_TEST: usize = 0xDE;
    pub const BLEND: usize = 0xDF;
    pub const SOURCE_FACTOR: usize = 0xE0;
    pub const TARGET_FACTOR: usize = 0xE1;
    /// Four.
    pub const DITHER: usize = 0xE2;
    pub const LOGIC: usize = 0xE6;
    pub const KEEPS_DEPTH: usize = 0xE7;
    pub const MASK: usize = 0xE8;
    pub const ALPHA_MASK: usize = 0xE9;
    pub const COPY: usize = 0xEA;
    pub const COPY_FROM_PLACE: usize = 0xEB;
    pub const COPY_TO_PLACE: usize = 0xEC;
    pub const COPY_SIZE: usize = 0xEE;
}

/// Numbers of 24 bits: an f32 without its last eight.
#[inline(always)]
pub fn float(bits: u32) -> f32 {
    f32::from_bits(bits << 8)
}

/// A matrix without its last row, column by column.
pub type Affine = [f32; 12];

#[derive(Clone)]
pub struct State {
    pub regs: [u32; 256],
    pub world: Affine,
    pub view: Affine,
    pub projection: [f32; 16],
    pub texture: Affine,
    pub bones: [Affine; 8],
}

impl State {
    pub fn new() -> Self {
        Self {
            regs: [0; 256],
            world: [0.0; 12],
            view: [0.0; 12],
            projection: [0.0; 16],
            texture: [0.0; 12],
            bones: [[0.0; 12]; 8],
        }
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("registers", &mut self.regs);
        let bones = self.bones.iter_mut().flatten();
        let numbers = self.world.iter_mut().chain(&mut self.view);
        let numbers = numbers.chain(&mut self.projection).chain(&mut self.texture);
        for number in numbers.chain(bones) {
            let mut bits = number.to_bits();
            codec.item(&mut bits);
            *number = f32::from_bits(bits);
        }
    }

    #[inline(always)]
    pub fn get(&self, command: usize) -> u32 {
        self.regs[command & 255]
    }

    #[inline(always)]
    pub fn is_on(&self, command: usize) -> bool {
        self.regs[command & 255] & 1 != 0
    }

    #[inline(always)]
    pub fn float(&self, command: usize) -> f32 {
        float(self.regs[command & 255])
    }

    pub fn floats(&self, first: usize) -> [f32; 3] {
        [0, 1, 2].map(|i| self.float(first + i))
    }

    /// Everything is overwritten, and nothing tested.
    pub fn clears(&self) -> bool {
        self.is_on(cmd::CLEAR)
    }

    /// Vertices are on the screen already.
    pub fn is_flat(&self) -> bool {
        self.get(cmd::VERTEX_TYPE) >> 23 & 1 != 0
    }

    pub fn has_texture(&self) -> bool {
        self.is_on(cmd::HAS_TEXTURE) && !self.clears()
    }
}
