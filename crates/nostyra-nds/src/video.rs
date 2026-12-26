//! The beam over both screens, and the picture for the frontend.

use nostyra_core_kit::state_fields;

use crate::capture::Capture;
use crate::console::{Console, ARM7, ARM9};
use crate::dma::Start;
use crate::interrupts::line;
use crate::memory::VRAM;
use crate::screen::{draw_line, Screen, Shows, View};
use crate::screen_layers::{darken, lighten, widen};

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

/// The lines that start transfers of the mode for each line: two behind the picture, as on
/// the Game Boy Advance.
const CAPTURE_LINES: std::ops::Range<u16> = 2..SCREEN as u16 + 2;

/// The sound is mixed whenever this many lines have passed: also at the end of the picture.
const SOUND_LINES: u16 = 8;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Video {
    /// The writable bits of DISPSTAT.
    status: [u16; 2],
    pub line: u16,
    pub line_start: u64,
    in_hblank: bool,
    /// The picture of this frame is captured.
    captures: bool,
    /// The next change.
    pub due: u64,
}

state_fields!(Video: status, line, line_start, in_hblank, captures, due);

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
    pub fn repair(&mut self, earliest: u64, now: u64) {
        self.line %= LINES;
        self.line_start = self.line_start.clamp(earliest, now);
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
                self.draw_line();
                self.screens.iter_mut().for_each(Screen::end_line);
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
        if at.is_multiple_of(SOUND_LINES) {
            self.catch_up_sound(now);
        }
        for side in [ARM9, ARM7] {
            let status = self.video.status[side];
            if at == wanted_line(status) && status >> 5 & 1 != 0 {
                self.request(side, line::LINE);
            }
        }
        if CAPTURE_LINES.contains(&at) {
            self.trigger_dma(ARM9, Start::Line, now);
        }
        if usize::from(at) < SCREEN {
            if at == 0 {
                self.vram.merge_overlaps(&mut self.memory);
                self.screens.iter_mut().for_each(Screen::begin_frame);
                self.video.captures = self.captures();
            }
            // Eight pixels at a time.
            for _ in 0..WIDTH / 8 {
                self.trigger_dma(ARM9, Start::Picture, now);
            }
        }
        if usize::from(at) == SCREEN {
            self.frame_done = true;
            if std::mem::take(&mut self.video.captures) {
                self.screens[0].capture_ends();
            }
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

    /// A capture was set up or stopped. If the 3D picture for it is already there, it is made
    /// again: so it is the same whether somebody looked at the first one or not.
    pub(crate) fn capture_changes(&mut self, now: u64) {
        if self.video.line >= RENDER_LINE && self.captures() {
            self.render(now);
        }
    }

    /// After loading a state that was made in mid-picture: a machine that falls asleep stops
    /// anywhere.
    pub(crate) fn restore_picture(&mut self) {
        let is_shown = usize::from(self.video.line) < SCREEN;
        if is_shown {
            self.vram.merge_overlaps(&mut self.memory);
        }
        if is_shown || self.video.line >= RENDER_LINE {
            let lists = self.gx.finished();
            self.raster.render(lists, &mut self.memory, &self.vram);
        }
    }

    fn render(&mut self, now: u64) {
        self.gx.catch_up(now);
        if self.is_visible || self.captures() {
            let lists = self.gx.finished();
            self.raster.render(lists, &mut self.memory, &self.vram);
        }
    }

    /// A line has been shown: draws it, if anybody looks, and captures it.
    fn draw_line(&mut self) {
        let line = usize::from(self.video.line);
        let capture = Capture::of(&self.screens[0]);
        let captures = self.video.captures && capture.has_line(line);
        if captures || self.is_visible && self.screens[0].has_solid() {
            self.raster.finish_line(line);
        }
        for unit in 0..2 {
            let is_captured = unit == 0 && captures;
            let screen = &self.screens[unit];
            let shows = screen.shows(unit);
            if self.is_visible && shows == Shows::Layers || is_captured && capture.uses_layers() {
                let view = View {
                    unit,
                    memory: &self.memory,
                    vram: &self.vram,
                    solid: self.raster.line(line),
                };
                draw_line(screen, &view, line, &mut self.layers);
            }
            if self.is_visible {
                self.show_line(unit, line, shows);
            }
            if is_captured {
                let layers = self.layers.top;
                self.capture_line(capture, line, &layers);
            }
        }
        self.fifo.count = 0;
    }

    /// Puts a line into the picture for the frontend.
    fn show_line(&mut self, unit: usize, line: usize, shows: Shows) {
        let is_on_top = (self.kept.power >> 15 & 1 != 0) == (unit == 0);
        let first = if is_on_top != self.swaps_screens {
            0
        } else {
            SCREEN
        };
        let lines = self.picture.as_chunks_mut::<WIDTH>().0;
        let Some(target) = lines.get_mut(first + line) else {
            return;
        };
        match shows {
            Shows::Off => {
                target.fill(0xFF_FFFF);
                return;
            }
            Shows::Blank => target.fill(0x3F_3F3F),
            Shows::Layers => *target = self.layers.top,
            Shows::Bank(bank) => {
                let place = VRAM + 0x2_0000 * bank + 2 * WIDTH * line;
                for (x, pixel) in target.iter_mut().enumerate() {
                    *pixel = widen(self.memory.half(place + 2 * x));
                }
            }
            Shows::MainMemory => {
                for (pixel, &color) in target.iter_mut().zip(&self.fifo.pixels) {
                    *pixel = widen(color);
                }
            }
        }
        match self.screens[unit].master_brightness() {
            (1, share) => target.iter_mut().for_each(|c| *c = lighten(*c, share)),
            (2, share) => target.iter_mut().for_each(|c| *c = darken(*c, share)),
            _ => {}
        }
        for color in target {
            // 6 bits to 8, and red goes to the top.
            let wide = *color << 2 | *color >> 4 & 0x03_0303;
            *color = (wide & 0xFF) << 16 | wide & 0xFF00 | wide >> 16;
        }
    }
}

/// A line of a picture that a DMA channel brings from main memory while it is shown.
#[derive(Clone, PartialEq, Debug)]
pub struct Fifo {
    pub pixels: [u16; WIDTH],
    count: u16,
}

state_fields!(Fifo: pixels, count);

impl Fifo {
    pub fn new() -> Self {
        Self {
            pixels: [0; WIDTH],
            count: 0,
        }
    }

    pub fn push(&mut self, pair: u32) {
        for color in [pair as u16, (pair >> 16) as u16] {
            self.pixels[usize::from(self.count) % WIDTH] = color;
            self.count = (self.count % WIDTH as u16 + 1) % WIDTH as u16;
        }
    }
}
