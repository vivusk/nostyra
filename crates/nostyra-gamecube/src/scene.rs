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
    /// The alpha that is written is a constant, whatever the test saw.
    pub fixed_alpha: bool,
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
    /// Operations on the bits of the picture are done, as far as blending can.
    pub logic: bool,
}

impl Raster {
    pub const BLENDS: u32 = 1;
    pub const WRITES_COLOUR: u32 = 1 << 3;
    pub const WRITES_ALPHA: u32 = 1 << 4;
    pub const SUBTRACTS: u32 = 1 << 11;
    pub const WRITES_DEPTH: u32 = 1 << 4;

    /// What is done with the bits of the picture instead of blending.
    pub fn operation(self) -> Option<u32> {
        let mode = self.blend;
        (self.logic && mode & Self::BLENDS == 0 && mode & 2 != 0).then_some(mode >> 12 & 15)
    }

    /// Only a constant alpha, where a draw with this state has just been.
    fn for_alpha(self) -> Self {
        let mut depth = self.depth & !Self::WRITES_DEPTH;
        if self.depth & Self::WRITES_DEPTH != 0 {
            // What was nearer before is as near as itself now: less, and greater.
            let or_equal = match self.depth >> 1 & 7 {
                1 => 3,
                4 => 6,
                other => other,
            };
            depth = depth & !(7 << 1) | or_equal << 1;
        }
        Self {
            blend: Self::WRITES_ALPHA,
            depth,
            ..self
        }
    }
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
    /// The colour is blended, but the alpha that is written is a constant.
    pub alpha_after: bool,
}

impl Draw {
    /// Blending needs the alpha that the shader made, so a constant one takes a second draw.
    fn alpha_draw(&self) -> Self {
        let shader = ShaderKey {
            fixed_alpha: true,
            ..(*self.shader).clone()
        };
        Self {
            shader: Arc::new(shader),
            raster: self.raster.for_alpha(),
            alpha_after: false,
            ..self.clone()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Copy {
    pub source: [u32; 4],
    pub to: u32,
    pub half: bool,
    pub format: u32,
    pub intensity: bool,
    pub from_depth: bool,
    /// The copy gets the frame buffer's alpha; without one it is solid.
    pub alpha: bool,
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
    /// Everything is there: puts in the draws that only write alpha.
    pub fn complete(&mut self) {
        let twice = |work: &Work| matches!(work, Work::Draw(draw) if draw.alpha_after);
        if !self.work.iter().any(twice) {
            return;
        }
        let list = std::mem::take(&mut self.work);
        self.work.reserve(list.len() * 2);
        for work in list {
            let after = match &work {
                Work::Draw(draw) if draw.alpha_after => Some(draw.alpha_draw()),
                _ => None,
            };
            self.work.push(work);
            self.work.extend(after.map(Work::Draw));
        }
    }

    /// Whether the television gets a new picture.
    pub fn shows(&self) -> bool {
        self.work
            .iter()
            .any(|work| matches!(work, Work::Copy(copy) if copy.show))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_constant_alpha_follows_what_is_blended() {
        let draw = |alpha_after, depth| Draw {
            shader: Arc::new(ShaderKey::default()),
            raster: Raster {
                blend: Raster::BLENDS | Raster::WRITES_COLOUR,
                depth,
                alpha: true,
                ..Raster::default()
            },
            vertex_block: 1,
            pixel_block: 2,
            textures: [TextureId::Memory(3); 8],
            samplers: [4; 8],
            scissor: [5; 4],
            first_index: 6,
            indices: 7,
            vertices_at: 8,
            alpha_after,
        };
        // Nearer, and written: the second draw is as near as the first.
        let less = 1 << 1 | 1 | Raster::WRITES_DEPTH;
        let mut scene = Scene::default();
        let works = [draw(false, less), draw(true, less), draw(true, 7 << 1 | 1)];
        scene.work.extend(works.map(Work::Draw));
        scene.complete();
        let draws: Vec<_> = scene
            .work
            .iter()
            .filter_map(|work| match work {
                Work::Draw(draw) => Some(draw),
                _ => None,
            })
            .collect();
        let of = |draw: &&Draw| {
            (
                draw.shader.fixed_alpha,
                draw.raster.blend,
                draw.raster.depth,
            )
        };
        let blended = Raster::BLENDS | Raster::WRITES_COLOUR;
        let seen: Vec<_> = draws.iter().map(of).collect();
        assert_eq!(
            seen,
            [
                (false, blended, less),
                (false, blended, less),
                (true, Raster::WRITES_ALPHA, 3 << 1 | 1),
                (false, blended, 7 << 1 | 1),
                (true, Raster::WRITES_ALPHA, 7 << 1 | 1),
            ]
        );
        assert!(draws
            .iter()
            .all(|draw| draw.first_index == 6 && draw.indices == 7));
    }
}
