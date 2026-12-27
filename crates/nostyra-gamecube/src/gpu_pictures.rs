//! What only the graphics chip has, for saved states: the frame buffer, which may be half
//! drawn, and copies of it that a game still uses as textures. A menu's background may be
//! a copy that was made once.
//!
//! All is kept in the console's own resolution, so that a state fits every device.

use crate::gpu::{
    block, order_picture, picture, write_level, Gpu, Ordered, Picture, COPY_BLOCK, COPY_USAGE,
};
use crate::gpu_pipelines::COLOUR;

/// Lines and columns that a picture may have.
const MOST: u32 = 1024;
const HEAD: usize = 12;
/// In place of a copy's address.
const FRAME: u32 = u32::MAX;
const DEPTHS: u32 = u32::MAX - 1;

/// The pictures of a state on their way, by address.
pub(crate) struct Pictures(Vec<(u32, Ordered)>);

impl Pictures {
    pub async fn bytes(self) -> Vec<u8> {
        let mut out = Vec::new();
        for (at, ordered) in self.0 {
            let [width, height] = ordered.size;
            let Some(pixels) = ordered.bytes().await else {
                continue;
            };
            for word in [at, width, height] {
                out.extend(word.to_le_bytes());
            }
            out.extend(pixels);
        }
        out
    }
}

impl Gpu {
    /// The frame buffer and the copies that went to these addresses, for `restore`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn pictures(&self, places: &[u32]) -> Vec<u8> {
        pollster::block_on(self.order_pictures(places).bytes())
    }

    /// Asks for them: they are as at this moment, whenever they come.
    pub(crate) fn order_pictures(&self, places: &[u32]) -> Pictures {
        let mut list = Vec::new();
        let mut keep = |at: u32, small: Picture| {
            list.push((at, order_picture(&self.device, &self.queue, &small)));
        };
        let (depths, none) = (&self.depth, &self.empty_depth());
        let colours = &self.copy_colours;
        keep(FRAME, self.shrunk(&self.colour, colours, none));
        keep(DEPTHS, self.shrunk(depths, &self.depth_bits, &depths.view));
        for &at in places {
            if let Some(copy) = self.copies.get(&at) {
                keep(at, self.shrunk(copy, colours, none));
            }
        }
        Pictures(list)
    }

    /// Brings the pictures back. What is damaged ends the list.
    pub fn restore(&mut self, mut bytes: &[u8]) {
        self.copies.clear();
        self.groups.clear();
        while let Some((head, rest)) = bytes.split_first_chunk::<HEAD>() {
            let word = |i: usize| u32::from_le_bytes(std::array::from_fn(|j| head[i * 4 + j]));
            let (at, width, height) = (word(0), word(1), word(2));
            let fits = |n: u32| (1..=MOST).contains(&n);
            if !fits(width) || !fits(height) {
                return;
            }
            let Some((pixels, rest)) = rest.split_at_checked((width * height * 4) as usize) else {
                return;
            };
            let small = picture(&self.device, [width, height], 1, COLOUR, COPY_USAGE);
            write_level(&self.queue, &small, 0, [width, height], pixels);
            match at {
                FRAME => self.fill(
                    &self.colour,
                    &small,
                    &self.copy_colours,
                    &self.empty_depth(),
                ),
                DEPTHS => self.restore_depths(&small),
                _ => {
                    self.copies.insert(at, small);
                }
            }
            bytes = rest;
        }
    }

    /// The picture without the finer resolution of this device.
    fn shrunk(
        &self,
        large: &Picture,
        pipeline: &wgpu::RenderPipeline,
        depth: &wgpu::TextureView,
    ) -> Picture {
        let size = [large.texture.width(), large.texture.height()].map(|n| (n / self.scale).max(1));
        let small = picture(&self.device, size, 1, COLOUR, COPY_USAGE);
        let from_depth = large.texture.format() != COLOUR;
        let from = if from_depth { &self.empty } else { large };
        self.fill(&small, from, pipeline, depth);
        small
    }

    /// Draws one whole picture into another.
    fn fill(
        &self,
        to: &Picture,
        from: &Picture,
        pipeline: &wgpu::RenderPipeline,
        depth: &wgpu::TextureView,
    ) {
        let source = self.copy_group(&self.whole(), &from.view, depth);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.copy_pass(&mut encoder, to, pipeline, &source, 0);
        self.queue.submit([encoder.finish()]);
    }

    fn restore_depths(&self, small: &Picture) {
        let source = self.copy_group(&self.whole(), &small.view, &self.empty_depth());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut pass = self.pass(&mut encoder);
        pass.set_pipeline(&self.depth_back);
        pass.set_bind_group(0, &source, &[0]);
        pass.draw(0..3, 0..1);
        drop(pass);
        self.queue.submit([encoder.finish()]);
    }

    /// Constants for a whole picture with its alpha, in no special format.
    fn whole(&self) -> wgpu::Buffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: COPY_BLOCK,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let data = block([0.0, 0.0, 1.0, 1.0], [0.0; 4], [6, 0, 1, 0]);
        self.queue.write_buffer(&buffer, 0, &data);
        buffer
    }
}
