//! The video chip: its registers, its time, and the memory it draws from.
//!
//! Nothing runs along with the beam. Where it is follows from the clock, and lines are drawn
//! when something they are made from is about to change, or at the end of the frame.

use nostyra_core_kit::state_fields;

use crate::console::{Console, HEIGHT, IRQ_HBLANK, IRQ_VBLANK, IRQ_VCOUNT, WIDTH};
use crate::dma::Trigger;
use crate::memory::{OAM, PALETTE, ROM, VRAM};
use crate::ppu_line::{Changes, Colors, Drawn, KeptRow, BANKS, BLOCK_BITS};
use crate::ppu_sprites::Sprites;

pub const LINE: u64 = 1232;
pub const LINES: u64 = 228;
pub const FRAME: u64 = LINE * LINES;
/// Clocks from the start of a line until HBlank shows.
const HBLANK: u64 = 1006;
/// Where the beam is when the BIOS starts the game.
const START_LINE: u64 = 126;
const START_DOT: u64 = 930;
const VISIBLE: u64 = HEIGHT as u64;

/// Where the copy of the last 32 KiB of video memory is.
const MIRROR: usize = VRAM + 0x1_8000;

pub const FORCED_BLANK: u16 = 0x80;
pub const HBLANK_FREE: u16 = 0x20;
pub const SPRITES_IN_A_ROW: u16 = 0x40;
pub const SPRITES_ON: u16 = 0x1000;

/// Interrupt switches in DISPSTAT.
const VBLANK_SWITCH: u16 = 8;
const HBLANK_SWITCH: u16 = 0x10;
const VCOUNT_SWITCH: u16 = 0x20;

/// Rotation and scaling of BG2 or BG3.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Affine {
    /// PA to PD.
    pub matrix: [i16; 4],
    /// Start as written: X and Y with 8 fractional bits.
    pub start: [i32; 2],
    /// The start of the line to be drawn next.
    pub at: [i32; 2],
}

impl Affine {
    pub const EMPTY: Self = Self {
        matrix: [0; 4],
        start: [0; 2],
        at: [0; 2],
    };
}

state_fields!(Affine: matrix, start, at);

/// Registers as written, but for the unused bits.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Registers {
    pub control: u16,
    pub status: u16,
    pub green_swap: u16,
    pub backgrounds: [u16; 4],
    /// X and Y of each background.
    pub scroll: [[u16; 2]; 4],
    pub affine: [Affine; 2],
    /// Left and right (or top and bottom) of windows 0 and 1, the first in the upper byte.
    pub window_x: [u16; 2],
    pub window_y: [u16; 2],
    pub window_in: u16,
    pub window_out: u16,
    pub mosaic: u16,
    pub blend: u16,
    pub blend_weights: u16,
    pub blend_light: u16,
}

state_fields!(Registers: control, status, green_swap, backgrounds, scroll, affine, window_x,
    window_y, window_in, window_out, mosaic, blend, blend_weights, blend_light);

pub struct Ppu {
    pub registers: Registers,
    /// When line 0 of some frame began.
    origin: u64,
    /// The next line to draw, and when it is finished at the latest.
    next_line: u8,
    next_draw: u64,
    /// Video events up to here are done.
    handled: u64,

    // Not part of the state.
    /// The next of those events.
    next_event: u64,
    pub drawing: bool,
    pub pixels: Box<[u32]>,
    /// The palette in the form of `ppu_line`: backgrounds, then sprites.
    pub colors: Box<Colors>,
    pub sprites: Sprites,
    /// What the lines in `pixels` were made from: they stay if that is still the same.
    pub lines: Box<[Drawn; HEIGHT]>,
    /// The same for each background's part of them.
    pub rows: Box<[[KeptRow; 4]]>,
    pub changes: Changes,
}

state_fields!(Ppu: registers, origin, next_line, next_draw, handled);

impl Ppu {
    pub fn new() -> Self {
        Self {
            registers: Registers::default(),
            origin: 0,
            next_line: 0,
            next_draw: 0,
            handled: 0,
            next_event: 0,
            drawing: true,
            pixels: vec![0xFF_FFFF; WIDTH * HEIGHT].into_boxed_slice(),
            colors: Box::new(Colors::new()),
            sprites: Sprites::new(),
            lines: Box::new([Drawn::new(); HEIGHT]),
            rows: vec![[KeptRow::EMPTY; 4]; HEIGHT].into_boxed_slice(),
            changes: Changes::new(),
        }
    }

    pub fn reset(&mut self) {
        let pixels = std::mem::take(&mut self.pixels);
        *self = Self {
            pixels,
            drawing: self.drawing,
            ..Self::new()
        };
    }

    /// The beam is where the BIOS leaves it when the game begins.
    pub fn start_up(&mut self, clock: u64) {
        self.registers.control = FORCED_BLANK;
        for affine in &mut self.registers.affine {
            affine.matrix = [0x100, 0, 0, 0x100];
        }
        self.origin = clock - (START_LINE * LINE + START_DOT);
        self.next_line = START_LINE as u8;
        self.next_draw = self.origin + START_LINE * LINE + HBLANK;
        self.handled = clock;
    }

    pub fn start_frame(&mut self, drawing: bool) {
        self.drawing = drawing;
    }

    /// The next frame draws every line from the beginning.
    #[cfg(test)]
    pub fn forget_lines(&mut self) {
        self.lines.fill(Drawn::new());
        self.rows.fill([KeptRow::EMPTY; 4]);
    }

    pub fn picture(&self) -> &[u32] {
        &self.pixels
    }

    pub fn next_event(&self) -> u64 {
        self.next_event
    }

    /// Clocks since line 0 began.
    fn frame_time(&self, clock: u64) -> u64 {
        clock.wrapping_sub(self.origin) % FRAME
    }

    pub fn line(&self, clock: u64) -> u64 {
        self.frame_time(clock) / LINE
    }

    /// The first moment after `clock` at which the beam is at `time` in a frame.
    fn next_time(&self, clock: u64, time: u64) -> u64 {
        let now = self.frame_time(clock);
        clock
            + if time > now {
                time - now
            } else {
                time + FRAME - now
            }
    }

    fn vcount_target(&self) -> u64 {
        u64::from(self.registers.status >> 8)
    }

    /// Works out when the chip next has to do something by itself.
    fn schedule(&mut self, wants_hblank: bool) {
        let from = self.handled;
        let mut next = self.next_time(from, VISIBLE * LINE);
        if wants_hblank || self.registers.status & HBLANK_SWITCH != 0 {
            let in_line = self.frame_time(from) % LINE;
            let left = if in_line < HBLANK {
                HBLANK - in_line
            } else {
                HBLANK + LINE - in_line
            };
            next = next.min(from + left);
        }
        if self.registers.status & VCOUNT_SWITCH != 0 && self.vcount_target() < LINES {
            next = next.min(self.next_time(from, self.vcount_target() * LINE));
        }
        self.next_event = next;
    }

    fn shows_bitmap(&self) -> bool {
        self.registers.control & 7 >= 3
    }

    /// Bytes of video memory that belong to backgrounds.
    pub fn sprite_tiles(&self) -> usize {
        if self.shows_bitmap() {
            0x1_4000
        } else {
            0x1_0000
        }
    }

    #[cfg(test)]
    pub fn damage(&mut self, next_line: u8, next_draw: u64) {
        (self.next_line, self.next_draw) = (next_line, next_draw);
    }

    /// For times from a damaged file.
    pub fn repair(&mut self, clock: u64) {
        self.origin = self.origin.min(clock);
        self.handled = self.handled.clamp(clock.saturating_sub(FRAME), clock);
        // Lines up to the present were drawn before the state was saved.
        let line = (self.frame_time(clock) + LINE - HBLANK) / LINE;
        let line = if line < VISIBLE { line } else { 0 };
        self.next_line = line as u8;
        self.next_draw = self.next_time(clock, line * LINE + HBLANK);
    }

    /// What was written to a register, for writes of single bytes.
    pub fn written(&self, register: u32) -> u16 {
        let r = &self.registers;
        let index = register as usize;
        match register {
            0x00 => r.control,
            0x02 => r.green_swap,
            0x04 => r.status,
            0x08..=0x0E => r.backgrounds[(index - 0x08) / 2],
            0x10..=0x1E => r.scroll[(index - 0x10) / 4][index / 2 % 2],
            0x20..=0x3E => {
                let affine = &r.affine[(index - 0x20) / 16];
                match index % 16 {
                    0..=7 => affine.matrix[index % 16 / 2] as u16,
                    at => (affine.start[(at - 8) / 4] >> (8 * (at & 2))) as u16,
                }
            }
            0x40 | 0x42 => r.window_x[index / 2 % 2],
            0x44 | 0x46 => r.window_y[index / 2 % 2],
            0x48 => r.window_in,
            0x4A => r.window_out,
            0x4C => r.mosaic,
            0x50 => r.blend,
            0x52 => r.blend_weights,
            0x54 => r.blend_light,
            _ => 0,
        }
    }
}

impl Console {
    /// `None` for registers that cannot be read.
    pub(crate) fn read_video(&mut self, register: u32, clock: u64) -> Option<u16> {
        Some(match register {
            0x00 | 0x02 | 0x08..=0x0E | 0x48 | 0x4A | 0x50 | 0x52 => self.ppu.written(register),
            0x04 | 0x06 => {
                let ppu = &self.ppu;
                let time = ppu.frame_time(clock);
                let (line, dot) = (time / LINE, time % LINE);
                let next = if register == 4 && dot < HBLANK {
                    HBLANK - dot
                } else {
                    LINE - dot
                };
                self.waiting.until = self.waiting.until.min(clock + next);
                if register == 6 {
                    return Some(line as u16);
                }
                ppu.registers.status
                    | u16::from((VISIBLE..LINES - 1).contains(&line))
                    | u16::from(dot >= HBLANK) << 1
                    | u16::from(line == ppu.vcount_target()) << 2
            }
            _ => return None,
        })
    }

    pub(crate) fn write_video_register(&mut self, register: u32, value: u16, clock: u64) {
        self.catch_up_video(clock);
        if register == 4 {
            // What happened before is judged by the old switches.
            self.run_video_events(clock);
        }
        let ppu = &mut self.ppu;
        let r = &mut ppu.registers;
        let index = register as usize;
        match register {
            0x00 => {
                let was_bitmap = ppu.shows_bitmap();
                ppu.registers.control = value & !8;
                if ppu.shows_bitmap() != was_bitmap {
                    self.mirror_video_memory();
                }
            }
            0x02 => r.green_swap = value & 1,
            0x04 => {
                let before = r.status >> 8;
                r.status = value & 0xFF38;
                // The comparison goes on all the time: a new target can match at once.
                let line = ppu.line(clock);
                if before != value >> 8 && line == u64::from(value >> 8) && value & 0x20 != 0 {
                    self.request(IRQ_VCOUNT, clock);
                }
                self.schedule_video();
                self.attention();
            }
            0x08..=0x0E => {
                let index = (index - 0x08) / 2;
                r.backgrounds[index] = value & if index < 2 { 0xDFFF } else { 0xFFFF };
            }
            0x10..=0x1E => r.scroll[(index - 0x10) / 4][index / 2 % 2] = value & 0x1FF,
            0x20..=0x3E => {
                let affine = &mut r.affine[(index - 0x20) / 16];
                match index % 16 {
                    0..=7 => affine.matrix[index % 16 / 2] = value as i16,
                    at => {
                        let axis = (at - 8) / 4;
                        let old = affine.start[axis] as u32;
                        let new = if at & 2 == 0 {
                            old & 0xFFFF_0000 | u32::from(value)
                        } else {
                            old & 0xFFFF | u32::from(value) << 16
                        };
                        // 28 bits with a sign.
                        affine.start[axis] = (new << 4) as i32 >> 4;
                        affine.at[axis] = affine.start[axis];
                    }
                }
            }
            0x40 | 0x42 => r.window_x[index / 2 % 2] = value,
            0x44 | 0x46 => r.window_y[index / 2 % 2] = value,
            0x48 => r.window_in = value & 0x3F3F,
            0x4A => r.window_out = value & 0x3F3F,
            0x4C => r.mosaic = value,
            0x50 => r.blend = value & 0x3FFF,
            0x52 => r.blend_weights = value & 0x1F1F,
            0x54 => r.blend_light = value & 0x1F,
            _ => {}
        }
    }

    pub(crate) fn schedule_video(&mut self) {
        let wants_hblank =
            self.dma.waits_for(Trigger::HBlank) || self.dma.channels[3].waits_for(Trigger::Special);
        self.ppu.schedule(wants_hblank);
    }

    /// Interrupts, DMA and the end of the frame, in order, up to the present.
    pub(crate) fn run_video_events(&mut self, clock: u64) {
        while self.ppu.next_event <= clock {
            let at = self.ppu.next_event;
            self.ppu.handled = at;
            let time = self.ppu.frame_time(at);
            let (line, dot) = (time / LINE, time % LINE);
            let status = self.ppu.registers.status;
            if dot == 0 {
                if status & VCOUNT_SWITCH != 0 && line == self.ppu.vcount_target() {
                    self.request(IRQ_VCOUNT, at);
                }
                if line == VISIBLE {
                    self.catch_up_video(at);
                    self.frame_done = true;
                    for affine in &mut self.ppu.registers.affine {
                        affine.at = affine.start;
                    }
                    if status & VBLANK_SWITCH != 0 {
                        self.request(IRQ_VBLANK, at);
                    }
                    self.trigger_dma(Trigger::VBlank, at);
                }
            } else {
                if status & HBLANK_SWITCH != 0 {
                    self.request(IRQ_HBLANK, at);
                }
                if line < VISIBLE {
                    self.trigger_dma(Trigger::HBlank, at);
                }
                self.capture_video(line as u32, at);
            }
            self.schedule_video();
        }
        self.ppu.handled = self.ppu.handled.max(clock);
    }

    /// When the next line will be drawn, all before the present being done.
    pub(crate) fn next_line_drawn(&mut self) -> u64 {
        self.catch_up_video(self.time.clock);
        self.ppu.next_draw
    }

    /// Draws all lines that are finished before `clock`: what changes now is too late for
    /// them.
    #[inline(always)]
    pub(crate) fn catch_up_video(&mut self, clock: u64) {
        if clock >= self.ppu.next_draw {
            self.draw_lines(clock);
        }
    }

    #[inline(never)]
    fn draw_lines(&mut self, clock: u64) {
        while self.ppu.next_draw <= clock {
            let line = usize::from(self.ppu.next_line);
            if line >= HEIGHT {
                break;
            }
            if self.ppu.drawing {
                self.draw_line(line);
            }
            let ppu = &mut self.ppu;
            for (index, affine) in ppu.registers.affine.iter_mut().enumerate() {
                // Standing still while the background is off.
                if ppu.registers.control >> (10 + index) & 1 != 0 {
                    affine.at[0] = affine.at[0].wrapping_add(i32::from(affine.matrix[1]));
                    affine.at[1] = affine.at[1].wrapping_add(i32::from(affine.matrix[3]));
                }
            }
            ppu.next_line += 1;
            ppu.next_draw += LINE;
            if ppu.next_line == HEIGHT as u8 {
                ppu.next_line = 0;
                ppu.next_draw += FRAME - VISIBLE * LINE;
            }
        }
    }

    /// Writes to palette, video or sprite memory; `at` is the place in `memory`.
    #[inline(always)]
    pub(crate) fn write_video<const N: usize>(&mut self, at: usize, value: [u8; N], clock: u64) {
        let Some(old) = self.memory.get(at..at + N) else {
            return;
        };
        if old != value {
            self.catch_up_video(clock);
            self.memory[at..at + N].copy_from_slice(&value);
            self.video_changed(at, N);
        }
    }

    /// Copies `size` bytes within `memory` to RAM or video memory.
    pub(crate) fn write_block(&mut self, from: usize, to: usize, size: usize, clock: u64) {
        if to >= VRAM {
            if self.memory[from..from + size] == self.memory[to..to + size] {
                return;
            }
            self.catch_up_video(clock);
        }
        self.memory.copy_within(from..from + size, to);
        if to >= VRAM {
            self.video_changed(to, size);
        } else {
            self.ram_changed(to, size);
        }
    }

    /// Everything that is kept about video memory has to notice new contents.
    fn video_changed(&mut self, at: usize, size: usize) {
        match at {
            OAM.. => self.ppu.sprites.stale = true,
            PALETTE.. => {
                let first = (at - PALETTE) / 2;
                let last = (at + size - PALETTE).div_ceil(2);
                let banks = BANKS as usize;
                self.ppu
                    .changes
                    .mark(banks + first / 16, banks + (last - 1) / 16);
                for index in first..last {
                    let [low, high] = [0, 1].map(|i| self.memory[PALETTE + 2 * index + i]);
                    self.ppu.colors.set(index, u16::from_le_bytes([low, high]));
                }
            }
            _ => {
                // The last 32 KiB are there twice.
                let end = at + size;
                let [first, last] = [at, end - 1].map(|at| {
                    let place = at - VRAM;
                    (if place >= 0x1_8000 {
                        place - 0x8000
                    } else {
                        place
                    }) >> BLOCK_BITS
                });
                self.ppu.changes.mark(first.min(last), last.max(first));
                let halves = [(0x1_0000, 0x1_8000), (0x1_8000, 0x1_0000)];
                let hidden = if self.ppu.shows_bitmap() { 0x4000 } else { 0 };
                for (half, other) in halves {
                    let start = at.max(VRAM + half + hidden);
                    let end = end.min(VRAM + half + 0x8000);
                    if start < end {
                        let to = start - half + other;
                        self.memory.copy_within(start..end, to);
                    }
                }
                if hidden != 0 && end > MIRROR && at < MIRROR + hidden {
                    self.memory[MIRROR..MIRROR + hidden].fill(0);
                }
            }
        }
    }

    /// The end of video memory shows its last 32 KiB again. While bitmaps are shown the
    /// first half of that is empty: it belongs to the backgrounds then.
    fn mirror_video_memory(&mut self) {
        let last = VRAM + 0x1_0000;
        self.memory.copy_within(last..MIRROR, MIRROR);
        if self.ppu.shows_bitmap() {
            self.memory[MIRROR..MIRROR + 0x4000].fill(0);
        }
    }

    /// After loading a state.
    pub(crate) fn refresh_video(&mut self) {
        self.mirror_video_memory();
        self.ppu.changes.mark(0, BANKS as usize - 1);
        self.video_changed(PALETTE, OAM - PALETTE);
        self.video_changed(OAM, ROM - OAM);
    }

    /// Where a block of plain memory lies in `memory`, if it is in one piece there.
    pub(crate) fn block(&self, address: u32, size: u32) -> Option<usize> {
        let region = self.region(address);
        let start = region.place(address)?;
        let end = start + size as usize;
        let fits = match address >> 24 {
            2 | 3 | 5 | 7 => region.place(address + size - 1)? + 1 == end,
            6 => end <= VRAM + 0x1_8000 && region.place(address + size - 1)? + 1 == end,
            8..=13 => end <= self.memory.len() && address >> 25 == (address + size - 1) >> 25,
            _ => false,
        };
        fits.then_some(start)
    }
}
