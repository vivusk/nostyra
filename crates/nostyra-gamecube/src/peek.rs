//! The processor may look at single points of the frame buffer: Wind Waker does so to see
//! whether something stands before the sun. Waiting for the graphics chip would cost more
//! than the answer is worth, so a look gives what the same look found a field or two ago.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::console::Console;
use crate::gpu::{block, picture, Gpu, Picture, COPY_BLOCK, COPY_USAGE};
use crate::gpu_pipelines::COLOUR;
use crate::scene::{Work, EFB_HEIGHT, EFB_WIDTH};

/// Looks that are answered in one field.
pub const MOST: usize = 64;
/// Points to remember.
const KNOWN: usize = 4096;
/// What is seen before there is an answer: nothing, far away.
const FAR: u32 = 0xFF_FFFF;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Peek {
    pub x: u32,
    pub y: u32,
    pub depth: bool,
    /// Which look of the field it is.
    pub number: u32,
}

#[derive(Default)]
struct Found {
    points: HashMap<(u32, u32, bool), u32>,
    /// For points that move: what a field's looks found, one after the other.
    numbers: HashMap<(u32, bool), u32>,
}

/// Answers on the way from the renderer to the machine.
#[derive(Clone, Default)]
pub struct Answers(Arc<Mutex<Found>>);

impl Answers {
    fn get(&self, peek: &Peek) -> u32 {
        let found = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let place = (peek.x, peek.y, peek.depth);
        let known = found.points.get(&place);
        *known
            .or_else(|| found.numbers.get(&(peek.number, peek.depth)))
            .unwrap_or(if peek.depth { &FAR } else { &0 })
    }

    fn set(&self, peek: &Peek, value: u32) {
        let mut found = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if found.points.len() >= KNOWN {
            found.points.clear();
        }
        found.points.insert((peek.x, peek.y, peek.depth), value);
        found.numbers.insert((peek.number, peek.depth), value);
    }
}

impl Console {
    /// A read at 0x0800_0000 and above.
    pub fn peek(&mut self, at: u32, bytes: u32) -> u64 {
        self.run_commands();
        let recorder = &mut self.gx.recorder;
        let peek = Peek {
            x: at >> 2 & 0x3FF,
            y: at >> 12 & 0x3FF,
            depth: at >> 22 & 1 != 0,
            number: recorder.peeks,
        };
        if recorder.on && peek.x < EFB_WIDTH && peek.y < EFB_HEIGHT {
            recorder.peek(peek);
        }
        let value = u64::from(recorder.answers.get(&peek));
        match bytes {
            1 => value >> (24 - 8 * (at & 3)) & 0xFF,
            2 => value >> (16 - 8 * (at & 2)) & 0xFFFF,
            _ => value,
        }
    }
}

/// Points on their way out of the graphics chip.
pub(crate) struct Waiting {
    buffer: wgpu::Buffer,
    peeks: Vec<Peek>,
    done: Arc<Mutex<Option<bool>>>,
}

impl Gpu {
    /// Where the machine finds what its looks saw: for `Recorder::answers`.
    pub fn answers(&self) -> Answers {
        self.answers.clone()
    }

    /// The constants for one look.
    pub(crate) fn peek_block(peek: &Peek) -> Vec<u8> {
        let (width, height) = (EFB_WIDTH as f32, EFB_HEIGHT as f32);
        let corner = [peek.x as f32 / width, peek.y as f32 / height];
        block(
            [corner[0], corner[1], 1.0 / width, 1.0 / height],
            [0.0; 4],
            [6, 0, 1, 0],
        )
    }

    /// Notes what is at the points at the start of `work`; `at` is where their constants
    /// are.
    pub(crate) fn look(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        work: &[Work],
        constants: &wgpu::Buffer,
        at: u32,
    ) -> Waiting {
        let peeks: Vec<Peek> = work
            .iter()
            .map_while(|work| match work {
                Work::Peek(peek) => Some(*peek),
                _ => None,
            })
            .collect();
        let seen: Picture = picture(&self.device, [MOST as u32, 1], 1, COLOUR, COPY_USAGE);
        let source = self.copy_group(constants, &self.colour.view, &self.depth.view);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &seen.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for (i, peek) in (0..).zip(&peeks) {
            pass.set_pipeline(if peek.depth {
                &self.depth_bits
            } else {
                &self.copy_colours
            });
            pass.set_viewport(i as f32, 0.0, 1.0, 1.0, 0.0, 1.0);
            pass.set_bind_group(0, &source, &[at + i * COPY_BLOCK as u32]);
            pass.draw(0..3, 0..1);
        }
        drop(pass);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: MOST as u64 * 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            seen.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(MOST as u32 * 4),
                    rows_per_image: Some(1),
                },
            },
            seen.texture.size(),
        );
        Waiting {
            buffer,
            peeks,
            done: Arc::default(),
        }
    }

    /// Asks for the points, once the work that notes them is on its way.
    pub(crate) fn fetch(&mut self, looks: Vec<Waiting>) {
        for look in &looks {
            let done = look.done.clone();
            look.buffer
                .map_async(wgpu::MapMode::Read, .., move |result| {
                    let mut done = done.lock().unwrap_or_else(PoisonError::into_inner);
                    *done = Some(result.is_ok());
                });
        }
        self.looks.extend(looks);
    }

    /// Hands over the points that have come by now.
    pub(crate) fn answer(&mut self) {
        if self.looks.is_empty() {
            return;
        }
        let _ = self.device.poll(wgpu::PollType::Poll);
        let answers = &self.answers;
        self.looks.retain(|look| {
            let done = *look.done.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(there) = done else {
                return true;
            };
            if let Some(data) = there
                .then(|| look.buffer.get_mapped_range(..).ok())
                .flatten()
            {
                for (peek, &[r, g, b, a]) in look.peeks.iter().zip(data.as_chunks::<4>().0) {
                    let value = if peek.depth {
                        let depth = f32::from_le_bytes([r, g, b, a]);
                        ((depth * 16_777_216.0) as u32).min(FAR)
                    } else {
                        u32::from_be_bytes([a, r, g, b])
                    };
                    answers.set(peek, value);
                }
            }
            false
        });
    }
}
