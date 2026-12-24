//! The Mega Drive's video chip.
//!
//! Time is the console's master clock. Nothing happens here by itself: whoever wants to
//! know or change something calls [`Vdp::catch_up`] first, which works off all lines that
//! have begun by then. A line starts where the line counter goes up, which is just after
//! the visible part of the line before; its picture is drawn at once [`DRAW`] clocks later.

mod background;
mod dma;
mod lines;
mod pixels;
mod ports;
mod sprites;
#[cfg(test)]
mod tests;
mod timing;

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use lines::Line;
pub use ports::Request;
use sprites::SpriteRows;

pub const WIDTH: usize = 320;
pub const MAX_HEIGHT: usize = 240;
/// Master clocks per line.
pub const LINE: i32 = 3420;
/// 64 Ki words, written with 16 bytes per line: how far the processor's clock
/// may be ahead.
pub const LONGEST_COPY: i32 = 0x2_0000 / 16 * LINE;
/// When a line is drawn: changes that come later show on the next one.
const DRAW: i32 = 860;
/// When the frame interrupt comes within the first line after the picture.
pub const FRAME_INTERRUPT: i32 = 788;

/// Status bits.
const FIFO_EMPTY: u16 = 0x200;
const FIFO_FULL: u16 = 0x100;
const FRAME_DONE: u16 = 0x80;
const TOO_MANY_SPRITES: u16 = 0x40;
const COLLISION: u16 = 0x20;
const ODD_FIELD: u16 = 0x10;
const VBLANK: u16 = 0x08;
const HBLANK: u16 = 0x04;
const DMA_BUSY: u16 = 0x02;
const PAL: u16 = 0x01;

/// What happens next.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Start,
    Draw,
    FrameInterrupt,
}

/// Where the beam is when the console is switched on. Real ones start anywhere; Genesis Plus GX
/// starts here, so that games run in step in both cores.
pub const FIRST_LINE: u16 = 159;

pub struct Vdp {
    pub pal: bool,
    /// Whether lines have to be drawn.
    pub drawing: bool,
    /// Longs, first byte on top.
    vram: Box<[u32; 0x4000]>,
    cram: [u16; 64],
    vsram: [u16; 64],
    /// The chip's own copy of the first half of each sprite's entry.
    sprite_table: [u32; 80],
    registers: [u8; 24],

    address: u32,
    code: u8,
    half_command: bool,
    read_buffer: u16,
    /// Master clocks at which the last four writes are done.
    fifo: [i32; 4],
    dma_until: i32,
    fill_waits: bool,

    pub line: u16,
    line_start: i32,
    /// From line 0 until the picture ends, which it does once per frame, whatever the
    /// program does to its height in between.
    in_picture: bool,
    /// When the line after the last visible one began.
    picture_end: i32,
    step: Step,
    next_step: i32,
    line_counter: u8,
    line_interrupt: bool,
    frame_interrupt: bool,
    /// Sprite bits of the status.
    flags: u16,
    odd_field: bool,
    /// The last line had more sprite pixels than it can show.
    cut_off: bool,
    latched_position: Option<u16>,

    rows: SpriteRows,
    /// KiB of VRAM that changed since the lines were told.
    changed_pages: u64,
    vsram_changes: u32,
    palette_changes: u32,
    /// Normal, shadowed and highlighted colours.
    palette: Box<[u32; 256]>,
    lines: Box<[Line; MAX_HEIGHT]>,
    pixels: Vec<u32>,
}

state_fields!(Vdp: cram, vsram, sprite_table, registers, address, code, half_command,
    read_buffer, fifo, dma_until, fill_waits, line, line_start, in_picture, line_counter,
    line_interrupt, frame_interrupt, flags, odd_field, cut_off);

impl Vdp {
    pub fn new(pal: bool) -> Self {
        let mut vdp = Self {
            pal,
            drawing: true,
            vram: Box::new([0; 0x4000]),
            cram: [0; 64],
            vsram: [0; 64],
            sprite_table: [0; 80],
            registers: [0; 24],
            address: 0,
            code: 0,
            half_command: false,
            read_buffer: 0,
            fifo: [0; 4],
            dma_until: 0,
            fill_waits: false,
            line: FIRST_LINE,
            line_start: 0,
            in_picture: true,
            picture_end: 0,
            step: Step::Start,
            next_step: 0,
            line_counter: 0xFF,
            line_interrupt: false,
            frame_interrupt: false,
            flags: 0,
            odd_field: false,
            cut_off: false,
            latched_position: None,
            rows: SpriteRows::default(),
            changed_pages: 0,
            vsram_changes: 0,
            palette_changes: 0,
            palette: Box::new([0; 256]),
            lines: Box::new(std::array::from_fn(|_| Line::default())),
            pixels: vec![0; WIDTH * MAX_HEIGHT],
        };
        vdp.registers[15] = 2;
        vdp.refresh_palette();
        vdp
    }

    fn h40(&self) -> bool {
        self.registers[12] & 1 != 0
    }

    pub fn width(&self) -> usize {
        if self.h40() {
            320
        } else {
            256
        }
    }

    pub fn height(&self) -> usize {
        if self.registers[1] & 8 != 0 {
            240
        } else {
            224
        }
    }

    fn enabled(&self) -> bool {
        self.registers[1] & 0x40 != 0
    }

    fn shading(&self) -> bool {
        self.registers[12] & 8 != 0
    }

    /// Twice as many lines, half of them in each field.
    fn double_lines(&self) -> bool {
        self.registers[12] & 6 == 6
    }

    fn lines_per_frame(&self) -> u16 {
        if self.pal {
            313
        } else {
            262
        }
    }

    /// Pixels, lines [`WIDTH`] apart.
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// Works off everything that has begun by `now`.
    #[inline]
    pub fn catch_up(&mut self, now: i32) {
        while now >= self.next_step {
            self.do_step();
        }
    }

    fn do_step(&mut self) {
        let height = self.height() as u16;
        match self.step {
            Step::Start => {
                self.count_line(height);
                if !self.in_picture {
                    return self.end_line();
                }
                self.step = if self.line < height {
                    Step::Draw
                } else {
                    self.in_picture = false;
                    self.picture_end = self.line_start;
                    Step::FrameInterrupt
                };
                self.next_step = self.time_of_step();
            }
            Step::Draw => {
                self.visible_line(usize::from(self.line));
                self.end_line();
            }
            Step::FrameInterrupt => {
                self.frame_interrupt = true;
                self.odd_field = !self.odd_field;
                self.end_line();
            }
        }
    }

    fn end_line(&mut self) {
        self.line = (self.line + 1) % self.lines_per_frame();
        self.in_picture |= self.line == 0;
        self.line_start += LINE;
        self.step = Step::Start;
        self.next_step = self.time_of_step();
    }

    fn time_of_step(&self) -> i32 {
        self.line_start
            + match self.step {
                Step::Start => 0,
                Step::Draw => DRAW,
                Step::FrameInterrupt => FRAME_INTERRUPT,
            }
    }

    /// The line counter runs from the start of the first visible line to the end of the last.
    fn count_line(&mut self, height: u16) {
        if self.line > height {
            self.line_counter = self.registers[10];
        } else if self.line_counter == 0 {
            self.line_counter = self.registers[10];
            self.line_interrupt = true;
        } else {
            self.line_counter -= 1;
        }
    }

    /// Whether the sprites have left something in the status.
    pub fn has_flags(&self) -> bool {
        self.flags != 0
    }

    pub fn interrupt_level(&self) -> u8 {
        if self.frame_interrupt && self.registers[1] & 0x20 != 0 {
            6
        } else if self.line_interrupt && self.registers[0] & 0x10 != 0 {
            4
        } else {
            0
        }
    }

    pub fn interrupt_taken(&mut self, level: u8) {
        if level == 6 {
            self.frame_interrupt = false;
        } else {
            self.line_interrupt = false;
        }
    }

    /// The current line and when it began. Between two steps `line` is already the next one.
    fn position(&self, now: i32) -> (u16, i32) {
        if now < self.line_start {
            let line = match self.line {
                0 => self.lines_per_frame() - 1,
                line => line - 1,
            };
            (line, now - (self.line_start - LINE))
        } else {
            (self.line, now - self.line_start)
        }
    }

    /// The next time an interrupt may come or the picture ends. The latter is where the
    /// first line after the picture starts.
    pub fn next_event(&self) -> i32 {
        let height = self.height() as u16;
        let lines = self.lines_per_frame();
        let start = if self.step == Step::Start {
            self.line_start
        } else {
            // This line has been counted.
            self.line_start + LINE
        };
        let line = if self.step == Step::Start {
            self.line
        } else {
            (self.line + 1) % lines
        };
        let ahead = if self.in_picture || line == 0 {
            height.saturating_sub(line)
        } else {
            lines - line + height
        };
        let mut event = start + i32::from(ahead) * LINE;
        if self.step == Step::FrameInterrupt {
            event = event.min(self.next_step);
        }
        if self.registers[0] & 0x10 != 0 {
            // Lines still to be counted before the one that brings the interrupt.
            let (first, counter) = if line > height {
                (lines - line, self.registers[10])
            } else {
                (0, self.line_counter)
            };
            let wait = first + u16::from(counter);
            if wait <= ahead {
                event = event.min(start + i32::from(wait) * LINE);
            }
        }
        event
    }

    /// Like [`catch_up`](Self::catch_up), but stops at the end of the picture and returns
    /// when that was. The picture before ended at 0.
    pub fn catch_up_within_picture(&mut self, now: i32) -> Option<i32> {
        while now >= self.next_step && self.picture_end <= 0 {
            let below = usize::from(self.line) >= self.height();
            if self.step == Step::Start && self.in_picture && below {
                return Some(self.line_start);
            }
            self.do_step();
        }
        (self.picture_end > 0).then_some(self.picture_end)
    }

    /// Moves the clock's zero point.
    pub fn rebase(&mut self, clocks: i32) {
        self.line_start -= clocks;
        self.picture_end = 0;
        self.next_step -= clocks;
        self.dma_until = self.dma_until.saturating_sub(clocks);
        for done in &mut self.fifo {
            *done = done.saturating_sub(clocks);
        }
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>, now: i32) {
        codec.field("vram", &mut *self.vram);
        let mut step = self.step as u8;
        codec.field("step", &mut step);
        let mut latched = self.latched_position.map_or(-1, i32::from);
        codec.field("latched_position", &mut latched);
        StateItem::sync(self, codec);
        if codec.is_loading() {
            self.picture_end = 0;
            self.latched_position = u16::try_from(latched).ok();
            self.line %= self.lines_per_frame();
            self.line_start = self.line_start.clamp(-LINE, now + LINE);
            self.step = match step {
                1 if usize::from(self.line) < MAX_HEIGHT => Step::Draw,
                2 => Step::FrameInterrupt,
                _ => Step::Start,
            };
            self.next_step = self.time_of_step();
            let soon = now + LONGEST_COPY;
            self.dma_until = self.dma_until.min(soon);
            self.fifo = self.fifo.map(|done| done.min(soon));
            self.code &= 0x3F;
            self.address &= 0x1_FFFF;
            self.everything_changed();
        }
    }

    fn everything_changed(&mut self) {
        self.changed_pages = u64::MAX;
        self.vsram_changes = self.vsram_changes.wrapping_add(1);
        self.rows.stale = true;
        self.refresh_palette();
    }
}
