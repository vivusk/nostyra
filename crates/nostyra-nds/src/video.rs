//! The beam over both screens, and the picture for the frontend.

use nostyra_core_kit::state_fields;

use crate::console::{Console, ARM7, ARM9};
use crate::dma::Start;
use crate::interrupts::line;

pub const WIDTH: usize = 256;
/// Both screens, one above the other.
pub const HEIGHT: usize = 2 * SCREEN;
pub const SCREEN: usize = 192;
/// In cycles of 67 MHz: 355 dots of 12.
pub const LINE_TIME: u64 = 4260;
pub const LINES: u16 = 263;
/// When the pause at the end of a line begins.
const HBLANK_AT: u64 = 3212;
/// When the 3D picture for the next frame is drawn.
const RENDER_LINE: u16 = 215;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Video {
    /// DISPCNT of both 2D units.
    pub display: [u32; 2],
    /// The writable bits of DISPSTAT.
    status: [u16; 2],
    pub line: u16,
    line_start: u64,
    in_hblank: bool,
    /// The next change.
    pub due: u64,
}

state_fields!(Video: display, status, line, line_start, in_hblank, due);

impl Video {
    pub fn start(&mut self) {
        self.due = HBLANK_AT;
    }

    /// DISPSTAT and VCOUNT.
    pub fn read_status(&self, side: usize, now: u64) -> u32 {
        // Within a turn the time may be ahead of the events.
        let into_line = now.saturating_sub(self.line_start);
        let hblank = into_line % LINE_TIME >= HBLANK_AT;
        let status = self.status[side];
        let vblank = (SCREEN as u16..LINES - 1).contains(&self.line);
        u32::from(status)
            | u32::from(vblank)
            | u32::from(hblank) << 1
            | u32::from(self.line == wanted_line(status)) << 2
            | u32::from(self.line) << 16
    }

    pub fn write_status(&mut self, side: usize, value: u32, mask: u32) {
        let mask = mask as u16 & 0xFFB8;
        self.status[side] = self.status[side] & !mask | value as u16 & mask;
    }

    /// Brings values of a damaged state back into reach.
    pub fn repair(&mut self, now: u64) {
        self.line %= LINES;
        self.line_start = self.line_start.clamp(now.saturating_sub(LINE_TIME), now);
        self.due = self.line_start + if self.in_hblank { LINE_TIME } else { HBLANK_AT };
    }
}

fn wanted_line(status: u16) -> u16 {
    status >> 8 | (status & 0x80) << 1
}

impl Console {
    pub(crate) fn video_event(&mut self) {
        let now = self.video.due;
        if !self.video.in_hblank {
            self.video.in_hblank = true;
            self.video.due = self.video.line_start + LINE_TIME;
            for side in [ARM9, ARM7] {
                if self.video.status[side] >> 4 & 1 != 0 {
                    self.request(side, line::HBLANK);
                }
            }
            if usize::from(self.video.line) < SCREEN {
                self.trigger_dma(ARM9, Start::HBlank, now);
            }
            return;
        }
        let video = &mut self.video;
        video.in_hblank = false;
        video.line_start = now;
        video.due = now + HBLANK_AT;
        video.line = (video.line + 1) % LINES;
        let at = video.line;
        for side in [ARM9, ARM7] {
            let status = self.video.status[side];
            if at == wanted_line(status) && status >> 5 & 1 != 0 {
                self.request(side, line::LINE);
            }
        }
        if usize::from(at) == SCREEN {
            self.frame_done = true;
            for side in [ARM9, ARM7] {
                if self.video.status[side] >> 3 & 1 != 0 {
                    self.request(side, line::VBLANK);
                }
                self.trigger_dma(side, Start::VBlank, now);
            }
            self.gx.catch_up(now);
            self.gx.vblank(now);
            self.attend_gx(now);
        } else if at == RENDER_LINE {
            self.render(now);
        }
    }

    fn render(&mut self, now: u64) {
        self.gx.catch_up(now);
        if self.is_visible {
            let lists = self.gx.finished();
            self.raster.render(lists, &mut self.memory, &self.vram);
        }
    }

    /// Puts both screens together for the frontend.
    pub(crate) fn show_picture(&mut self) {
        if !self.is_visible {
            return;
        }
        let top_is_a = self.kept.power >> 15 & 1 != 0;
        for (screen, target) in self.picture.chunks_mut(WIDTH * SCREEN).enumerate() {
            let unit = usize::from((screen == 0) != top_is_a);
            let palette = crate::memory::PALETTES + 0x400 * unit;
            let backdrop = wide_color(self.memory.half(palette));
            let has_3d = unit == 0 && self.video.display[0] >> 3 & 1 != 0;
            if self.video.display[unit] >> 16 & 3 != 1 {
                target.fill(0xFF_FFFF);
            } else if has_3d && self.video.display[0] >> 8 & 1 != 0 {
                for (pixel, &color) in target.iter_mut().zip(self.raster.image().iter()) {
                    *pixel = over_backdrop(color, backdrop);
                }
            } else {
                target.fill(backdrop);
            }
        }
    }
}

/// 15 bits to 24, by way of the 18 bits that the screens have.
pub fn wide_color(color: u16) -> u32 {
    let channel = |at: u32| {
        let value = u32::from(color) >> at & 31;
        value << 3 | value >> 3
    };
    channel(0) << 16 | channel(5) << 8 | channel(10)
}

/// A pixel of the 3D picture (6 bits per colour from bits 0, 8 and 16, alpha from 24) over
/// what lies behind.
fn over_backdrop(color: u32, backdrop: u32) -> u32 {
    let alpha = color >> 24 & 31;
    if alpha == 0 {
        return backdrop;
    }
    let channel = |at: u32, back: u32| {
        let front = color >> at & 63;
        let front = front << 2 | front >> 4;
        (front * (alpha + 1) + (backdrop >> back & 255) * (31 - alpha)) >> 5
    };
    channel(0, 16) << 16 | channel(8, 8) << 8 | channel(16, 0)
}
