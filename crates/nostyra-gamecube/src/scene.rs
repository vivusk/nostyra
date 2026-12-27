//! What a frame needs from the GPU, without the GPU: the processor's side fills it, and it
//! may be drawn on another thread.

use std::sync::Arc;

use crate::peek::Peek;

pub const EFB_WIDTH: u32 = 640;
pub const EFB_HEIGHT: u32 = 528;
/// Vertex bytes before the texture coordinates.
pub const VERTEX_HEAD: usize = 44;
/// Four-number rows of the vertex shader's constants, and of the pixel shader's.
pub const VERTEX_ROWS: usize = 208;
pub const PIXEL_ROWS: usize = 32;

pub type VertexBlock = [[f32; 4]; VERTEX_ROWS];
pub type PixelBlock = [[f32; 4]; PIXEL_ROWS];

/// Everything that shapes the shader's program.
#[derive(Clone, PartialEq, Eq, Hash, Default, Debug)]
pub struct ShaderKey {
    pub coordinates: u8,
    pub channels: u8,
    /// Which colours the vertices bring.
    pub vertex_colours: u8,
    pub texgens: [u32; 8],
    pub post: [u32; 8],
    pub dual: bool,
    /// Colour 0 and 1, alpha 0 and 1.
    pub lighting: [u32; 4],
    pub stages: u8,
    pub indirect_stages: u8,
    pub orders: [u32; 8],
    pub colour_env: [u32; 16],
    pub alpha_env: [u32; 16],
    pub constants: [u32; 8],
    pub indirect: [u32; 16],
    pub indirect_orders: u32,
    pub alpha_test: u32,
    pub fog: u32,
    pub depth_texture: u32,
    /// Lines or points instead of triangles, see `wide::shape`.
    pub wide: u32,
}

/// Blending, depth and culling, as the registers have them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct Raster {
    pub blend: u32,
    pub depth: u32,
    pub cull: u32,
    /// The frame buffer keeps alpha.
    pub alpha: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum TextureId {
    #[default]
    None,
    Memory(u32),
    /// A copy out of the frame buffer, by the address it went to.
    Copy(u32),
}

pub struct TextureData {
    pub id: u32,
    pub width: u32,
    pub height: u32,
    /// RGBA, one after the other.
    pub levels: Vec<Vec<u8>>,
}

#[derive(Clone)]
pub struct Draw {
    pub shader: Arc<ShaderKey>,
    pub raster: Raster,
    pub vertex_block: u32,
    pub pixel_block: u32,
    pub textures: [TextureId; 8],
    /// Wrapping and filtering per texture.
    pub samplers: [u32; 8],
    pub scissor: [u32; 4],
    pub first_index: u32,
    pub indices: u32,
    /// Where the draw's vertices begin, in bytes.
    pub vertices_at: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Copy {
    pub source: [u32; 4],
    pub to: u32,
    pub half: bool,
    pub format: u32,
    pub intensity: bool,
    pub from_depth: bool,
    pub clear: Option<([f32; 4], f32)>,
    pub clear_mask: [bool; 3],
    /// Goes to the television instead of a texture.
    pub show: bool,
}

pub enum Work {
    Draw(Draw),
    Copy(Copy),
    /// The processor looks at a point.
    Peek(Peek),
}

#[derive(Default)]
pub struct Scene {
    pub vertices: Vec<u8>,
    pub indices: Vec<u32>,
    pub vertex_blocks: Vec<VertexBlock>,
    pub pixel_blocks: Vec<PixelBlock>,
    pub textures: Vec<TextureData>,
    /// Textures that no later draw uses.
    pub dropped: Vec<u32>,
    pub work: Vec<Work>,
}

impl Scene {
    /// Whether the television gets a new picture.
    pub fn shows(&self) -> bool {
        self.work
            .iter()
            .any(|work| matches!(work, Work::Copy(copy) if copy.show))
    }
}
