//! Display capture: the first 2D unit's picture goes back into video memory.

use crate::console::Console;
use crate::memory::{MARK_BITS, VRAM};
use crate::screen::{Screen, CAPTURE};
use crate::screen_layers::narrow;
use crate::video::WIDTH;

const BANK: usize = 0x2_0000;
const THERE: u16 = 0x8000;

/// DISPCAPCNT.
#[derive(Clone, Copy)]
pub struct Capture(u32);

impl Capture {
    pub fn of(screen: &Screen) -> Self {
        Self(screen.register(CAPTURE))
    }

    pub fn is_on(self) -> bool {
        self.0 >> 31 != 0
    }

    fn size(self) -> [usize; 2] {
        [[128, 128], [256, 64], [256, 128], [256, 192]][(self.0 >> 20 & 3) as usize]
    }

    pub fn has_line(self, line: usize) -> bool {
        line < self.size()[1]
    }

    /// Whether the picture of the layers or the 3D picture is needed.
    fn uses_picture(self) -> bool {
        self.0 >> 29 & 3 != 1
    }

    pub fn uses_layers(self) -> bool {
        self.uses_picture() && self.0 >> 24 & 1 == 0
    }

    /// Blends two pixels of 15 bits, whose upper bit says that they are there.
    fn blend(self, a: u16, b: u16) -> u16 {
        let shares = [self.0 & 31, self.0 >> 8 & 31].map(|share| share.min(16));
        let share_a = if a & THERE != 0 { shares[0] } else { 0 };
        let share_b = if b & THERE != 0 { shares[1] } else { 0 };
        let channel = |at: u32| {
            let (a, b) = (u32::from(a) >> at & 31, u32::from(b) >> at & 31);
            ((a * share_a + b * share_b) >> 4).min(31) << at
        };
        let there = if share_a | share_b != 0 { THERE } else { 0 };
        (channel(0) | channel(5) | channel(10)) as u16 | there
    }
}

impl Console {
    /// Captures a line. `layers` is the finished line of the layers.
    pub(crate) fn capture_line(&mut self, capture: Capture, line: usize, layers: &[u32; WIDTH]) {
        let target = (capture.0 >> 16 & 3) as usize;
        // It has to belong to the processor.
        if self.vram.control[target] & 0x87 != 0x80 {
            return;
        }
        let width = capture.size()[0];
        let mut pixels = [0u16; WIDTH];
        if capture.uses_layers() {
            for (pixel, &color) in pixels.iter_mut().zip(layers) {
                *pixel = narrow(color) | THERE;
            }
        } else if capture.uses_picture() {
            for (pixel, &color) in pixels.iter_mut().zip(self.raster.line(line)) {
                let there = if color >> 24 & 31 != 0 { THERE } else { 0 };
                *pixel = narrow(color) | there;
            }
        }
        if capture.0 >> 29 & 3 != 0 {
            let screen = &self.screens[0];
            let bank = (screen.control() >> 18 & 3) as usize;
            // The picture shown from video memory always begins at its start.
            let first = if screen.control() >> 16 & 3 == 2 {
                0
            } else {
                (capture.0 >> 26 & 3) as usize * 0x8000
            };
            for (x, pixel) in pixels[..width].iter_mut().enumerate() {
                let other = if capture.0 >> 25 & 1 != 0 {
                    self.fifo.pixels[x]
                } else {
                    let at = (first + 2 * (line * width + x)) % BANK;
                    self.memory.half(VRAM + BANK * bank + at)
                };
                *pixel = if capture.uses_picture() {
                    capture.blend(*pixel, other)
                } else {
                    other
                };
            }
        }
        let first = (capture.0 >> 18 & 3) as usize * 0x8000 + 2 * line * width;
        for (i, block) in pixels[..width].chunks(1 << (MARK_BITS - 1)).enumerate() {
            let place = VRAM + BANK * target + (first + (i << MARK_BITS)) % BANK;
            for (x, pixel) in block.iter().enumerate() {
                self.memory.set(place + 2 * x, pixel.to_le_bytes());
            }
            self.changed(place, 1 << MARK_BITS);
        }
    }

    /// Whether the 3D picture has to be made although nobody looks: something of it may go
    /// into video memory.
    pub(crate) fn captures(&self) -> bool {
        Capture::of(&self.screens[0]).is_on()
    }
}
