//! The GPU: its ports, status and settings.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::beam::Beam;
use crate::console::Console;
use crate::gpu_commands::NO_CLUT;
use crate::interrupts::line;
use crate::memory::zeroed;
use crate::paint::Vram;
use crate::transfer::Transfer;

/// What the next word for GP0 is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Part of a command.
    Command,
    /// Pixels for video memory.
    Receive,
    /// The same as `Command`, while the program can fetch pixels.
    Send,
    /// The next corner of a line, or its end.
    Line,
}

impl StateItem for Phase {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let mut number = *self as u8;
        number.sync(codec);
        *self = match number {
            1 => Self::Receive,
            2 => Self::Send,
            3 => Self::Line,
            _ => Self::Command,
        };
    }
}

pub struct Gpu {
    pub beam: Beam,
    pub vram: Box<Vram>,
    /// The settings as in the status register, and the interrupt.
    pub(crate) status: u32,
    /// What a read of the data port gives.
    latch: u32,
    /// When the last command is done.
    pub(crate) busy_until: u64,
    pub(crate) phase: Phase,
    /// A command that is not complete yet.
    pub(crate) command: [u32; 16],
    pub(crate) received: u32,
    pub(crate) transfer: Transfer,
    /// Texture window, corners of the drawing area and drawing offset, as in the commands.
    pub(crate) window: u32,
    pub(crate) area: [u32; 2],
    pub(crate) offset: u32,
    /// Whether rectangles turn their texture around: columns and lines.
    pub(crate) flips: u32,
    /// The palette that was used last, and where it came from.
    pub(crate) clut: [u16; 256],
    pub(crate) clut_place: u32,
    /// Texture pages in the second half of a larger memory can be chosen.
    pub(crate) has_large_memory: bool,
    /// Upper left corner of the display in video memory, as in the command.
    pub(crate) display: u32,
    /// With interlace: which lines can be drawn now.
    pub(crate) draws_odd_lines: bool,
}
state_fields!(Gpu: beam, status, latch, busy_until, phase, command, received, transfer, window,
    area, offset, flips, clut, clut_place, has_large_memory, display, draws_odd_lines);

/// The GPU never has more to do than this, about four seconds in processor cycles. So much
/// only comes together when a program does not look whether anything is done. Then commands
/// are lost, as they are on the hardware much sooner.
pub const MOST_WORK: u64 = 1 << 27;
/// A processor that is so far ahead of the GPU, about a picture, has to wait.
const CPU_LEAD: u64 = 1 << 19;

pub mod status {
    pub const DISPLAY_OFF: u32 = 1 << 23;
    pub const INTERRUPT: u32 = 1 << 24;
    pub const RESET: u32 = 0x1480_2000;
    /// The bits that settings change.
    pub const KEPT: u32 = 0x61FF_DFFF;
}

impl Gpu {
    pub fn new(pal: bool) -> Self {
        Self {
            beam: Beam::new(pal),
            vram: zeroed(),
            status: status::RESET & status::KEPT,
            latch: 0,
            busy_until: 0,
            phase: Phase::Command,
            command: [0; 16],
            received: 0,
            transfer: Transfer::default(),
            window: 0,
            area: [0; 2],
            offset: 0,
            flips: 0,
            clut: [0; 256],
            clut_place: NO_CLUT,
            has_large_memory: false,
            display: 0,
            draws_odd_lines: false,
        }
    }

    pub fn busy_until(&self) -> u64 {
        self.busy_until
    }

    /// Whether the DMA controller can move something now.
    pub fn is_ready_for_dma(&self) -> bool {
        match self.status >> 29 & 3 {
            0 => false,
            3 => self.phase == Phase::Send,
            _ => true,
        }
    }

    pub fn read_data(&mut self) -> u32 {
        if self.phase == Phase::Send {
            self.latch = self.send();
        }
        self.latch
    }

    pub fn read_status(&self, now: u64) -> u32 {
        let is_idle = now >= self.busy_until;
        let takes_command = is_idle && self.phase == Phase::Command && self.received == 0;
        let has_pixels = self.phase == Phase::Send;
        let takes_block = is_idle && (self.received == 0 || self.phase == Phase::Receive);
        let request = match self.status >> 29 & 3 {
            0 => false,
            1 => true,
            2 => takes_block,
            _ => has_pixels,
        };
        let (line, _) = self.beam.position(now);
        let odd = if self.beam.in_vertical_blank(line) {
            false
        } else if self.beam.interlaced {
            self.beam.odd
        } else {
            line & 1 != 0
        };
        let field = !self.beam.interlaced || self.beam.odd;
        self.status & !(1 << 13)
            | u32::from(field) << 13
            | u32::from(request) << 25
            | u32::from(takes_command) << 26
            | u32::from(has_pixels) << 27
            | u32::from(takes_block) << 28
            | u32::from(odd) << 31
    }

    /// GP1.
    fn write_control(&mut self, value: u32, now: u64) {
        match value >> 24 & 0x3F {
            0 => {
                self.clear_commands(now);
                self.status = status::RESET & status::KEPT;
                self.window = 0;
                self.area = [0; 2];
                self.offset = 0;
                self.flips = 0;
                self.display = 0;
                self.beam.horizontal = [0x200, 0x200 + 2560];
                self.beam.vertical = [0x10, 0x100];
                self.set_mode(0, now);
            }
            1 => self.clear_commands(now),
            2 => self.status &= !status::INTERRUPT,
            3 => self.status = self.status & !status::DISPLAY_OFF | (value & 1) << 23,
            4 => self.status = self.status & !(3 << 29) | (value & 3) << 29,
            5 => self.display = value & 0x7_FFFF,
            6 => self.beam.horizontal = [value & 0xFFF, value >> 12 & 0xFFF],
            7 => self.beam.vertical = [value & 0x3FF, value >> 10 & 0x3FF],
            8 => self.set_mode(value, now),
            9 => self.has_large_memory = value & 1 != 0,
            0x10..=0x1F => {
                self.latch = match value & 15 {
                    2 => self.window,
                    3 => self.area[0],
                    4 => self.area[1],
                    5 => self.offset,
                    7 => 2,
                    8 => 0,
                    _ => self.latch,
                }
            }
            _ => {}
        }
    }

    fn clear_commands(&mut self, now: u64) {
        self.phase = Phase::Command;
        self.received = 0;
        self.clut_place = NO_CLUT;
        self.busy_until = self.busy_until.min(now);
    }

    fn set_mode(&mut self, value: u32, now: u64) {
        self.status = self.status & !0x7F_4000
            | (value & 0x3F) << 17
            | (value >> 6 & 1) << 16
            | (value >> 7 & 1) << 14;
        self.beam.set_standard(value & 8 != 0, now);
        self.beam.interlaced = value & 0x20 != 0;
        self.beam.divider = if value & 0x40 != 0 {
            7
        } else {
            [10, 8, 5, 4][value as usize & 3]
        };
    }

    pub fn repair(&mut self, earliest_picture: u64, now: u64) {
        self.status &= status::KEPT;
        self.received = self.received.min(15);
        self.busy_until = self.busy_until.min(now + 2 * MOST_WORK);
        self.transfer.repair();
        self.beam.repair(earliest_picture, now);
    }
}

impl Console {
    /// Words for GP0.
    pub(crate) fn write_gpu(&mut self, words: impl IntoIterator<Item = u32>, now: u64) {
        let was = self.gpu.status;
        for word in words {
            self.gpu.write_command(word, now);
        }
        if !was & self.gpu.status & status::INTERRUPT != 0 {
            self.interrupts.request(line::GPU);
        }
    }

    /// A word that the program itself sends. On the hardware it would be lost if too many
    /// are waiting already; here the program waits.
    pub(crate) fn send_to_gpu(&mut self, word: u32, now: u64) {
        let ready = self.gpu.busy_until().saturating_sub(CPU_LEAD);
        let wait = ready.saturating_sub(now).min(CPU_LEAD);
        self.clock += wait;
        self.write_gpu([word], now + wait);
    }

    pub(crate) fn write_gpu_control(&mut self, word: u32, now: u64) {
        // The display settings are the clocks of two timers.
        for index in 0..2 {
            self.update_timer(index, now);
        }
        self.gpu.write_control(word, now);
        for index in 0..2 {
            self.restart_timer(index, now);
        }
        self.schedule_video(now);
        self.serve_dma(crate::dma::channel::GPU, now);
    }
}
