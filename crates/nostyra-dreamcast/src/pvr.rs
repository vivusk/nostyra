//! The graphics chip: its registers, and the beam that shows the picture.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::asic::normal;
use crate::bus::{Bus, Event, CLOCK};
use crate::renderer::Renderer;
use crate::tiles::Tiles;
use crate::vram::Vram;

/// Offsets of registers from 0x005F8000.
pub mod reg {
    pub const ID: u32 = 0x00;
    pub const REVISION: u32 = 0x04;
    pub const SOFT_RESET: u32 = 0x08;
    pub const START: u32 = 0x14;
    pub const PARAMETERS: u32 = 0x20;
    pub const REGIONS: u32 = 0x2C;
    pub const BORDER: u32 = 0x40;
    pub const SHOW_CONTROL: u32 = 0x44;
    pub const DRAW_CONTROL: u32 = 0x48;
    pub const DRAW_STRIDE: u32 = 0x4C;
    pub const SHOW_1: u32 = 0x50;
    pub const SHOW_2: u32 = 0x54;
    pub const SHOW_SIZE: u32 = 0x5C;
    pub const DRAW_1: u32 = 0x60;
    pub const DRAW_2: u32 = 0x64;
    pub const CLIP_X: u32 = 0x68;
    pub const CLIP_Y: u32 = 0x6C;
    pub const SHADOW: u32 = 0x74;
    pub const FORMAT: u32 = 0x7C;
    pub const BACK_DEPTH: u32 = 0x88;
    pub const BACK: u32 = 0x8C;
    pub const FEED: u32 = 0x98;
    pub const FOG_COLOR_TABLE: u32 = 0xB0;
    pub const FOG_COLOR_CORNERS: u32 = 0xB4;
    pub const FOG_DENSITY: u32 = 0xB8;
    pub const COLOR_MOST: u32 = 0xBC;
    pub const COLOR_LEAST: u32 = 0xC0;
    pub const LINE_INTERRUPT: u32 = 0xC8;
    pub const PICTURE_INTERRUPT: u32 = 0xCC;
    pub const SYNC_CONTROL: u32 = 0xD0;
    pub const SYNC_LOAD: u32 = 0xD8;
    pub const SYNC_BLANK: u32 = 0xDC;
    pub const TEXTURE_CONTROL: u32 = 0xE4;
    pub const VIDEO_CONTROL: u32 = 0xE8;
    pub const VIDEO_Y: u32 = 0xF0;
    pub const SCALER: u32 = 0xF4;
    pub const PALETTE_FORMAT: u32 = 0x108;
    pub const SYNC_STATUS: u32 = 0x10C;
    pub const ALPHA_LIMIT: u32 = 0x11C;
    pub const LISTS_BASE: u32 = 0x124;
    pub const DATA_BASE: u32 = 0x128;
    pub const LISTS_LIMIT: u32 = 0x12C;
    pub const DATA_LIMIT: u32 = 0x130;
    pub const LISTS_NEXT: u32 = 0x134;
    pub const DATA_NEXT: u32 = 0x138;
    pub const TILE_CLIP: u32 = 0x13C;
    pub const LISTS_CONTROL: u32 = 0x140;
    pub const LISTS_START: u32 = 0x144;
    pub const YUV_BASE: u32 = 0x148;
    pub const YUV_CONTROL: u32 = 0x14C;
    pub const YUV_COUNT: u32 = 0x150;
    pub const LISTS_GO_ON: u32 = 0x160;
    pub const LISTS_FIRST: u32 = 0x164;
    pub const FOG_TABLE: u32 = 0x200;
    pub const TILE_POINTERS: u32 = 0x600;
    pub const PALETTE: u32 = 0x1000;
}

pub const REGISTERS: usize = 0x2000 / 4;

/// The registers alone, for all who read them.
pub struct Registers(pub [u32; REGISTERS]);

impl StateItem for Registers {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.item(&mut self.0);
    }
}

impl Registers {
    #[inline(always)]
    pub fn get(&self, offset: u32) -> u32 {
        self.0[offset as usize / 4 % REGISTERS]
    }

    #[inline(always)]
    pub fn set(&mut self, offset: u32, value: u32) {
        self.0[offset as usize / 4 % REGISTERS] = value;
    }

    /// Half cycles of the SH-4 for `lines` lines.
    fn time_of(&self, lines: u32) -> u64 {
        let dots = u64::from(self.get(reg::SYNC_LOAD) & 0x3FF) + 1;
        let rate = if self.get(reg::SHOW_CONTROL) >> 23 & 1 != 0 {
            27_000_000
        } else {
            13_500_000
        };
        u64::from(lines) * dots * CLOCK / rate
    }

    /// The line that the beam is on, so long after it began a passage.
    fn line_at(&self, time: u64) -> u32 {
        let whole = 1 << 12;
        let line = (time * whole + whole - 1) / self.time_of(whole as u32).max(1);
        let line = line.min(0x400) as u32;
        // The times are rounded, so it may be the next one.
        let line = line + u32::from(self.time_of(line + 1) <= time);
        line - u32::from(line > 0 && self.time_of(line) > time)
    }

    /// The next line after `line` where something happens.
    fn next_line(&self, line: u32) -> u32 {
        let lines = self.lines();
        let at_line = self.get(reg::LINE_INTERRUPT);
        let wanted = at_line & 0x3FF;
        let wanted = match at_line >> 12 & 3 {
            0 => wanted,
            1 if wanted != 0 => (line / wanted + 1) * wanted,
            1 => lines,
            _ => line + 1,
        };
        let interrupts = self.get(reg::PICTURE_INTERRUPT);
        let events = [
            interrupts & 0x3FF,
            interrupts >> 16 & 0x3FF,
            wanted,
            self.last_line(),
        ];
        let events = events.into_iter().filter(|&event| event > line);
        events.min().unwrap_or(lines).min(lines)
    }

    /// Where a picture ends. Whatever a program sets, there has to be an end.
    fn last_line(&self) -> u32 {
        (self.get(reg::SYNC_BLANK) & 0x3FF).min(self.lines() - 1)
    }

    /// Lines of one passage of the beam.
    fn lines(&self) -> u32 {
        let lines = (self.get(reg::SYNC_LOAD) >> 16 & 0x3FF) + 1;
        if self.is_interlaced() {
            lines / 2
        } else {
            lines
        }
        .max(16)
    }

    pub fn is_interlaced(&self) -> bool {
        self.get(reg::SYNC_CONTROL) & 1 << 4 != 0
    }

    pub fn is_pal(&self) -> bool {
        self.get(reg::SYNC_CONTROL) & 1 << 7 != 0
    }

    pub fn frame_rate(&self) -> f64 {
        CLOCK as f64 / self.time_of(self.lines()).max(1) as f64
    }
}

pub struct Pvr {
    pub registers: Registers,
    pub vram: Vram,
    pub tiles: Tiles,
    /// Lists that are complete, as bits of their interrupts.
    pub finished_lists: u32,
    pub renderer: Renderer,
    /// The beam's line, when it got there, and which of the two half pictures it draws.
    line: u32,
    line_since: u64,
    field: u32,
    /// Pieces of a film on their way into memory.
    yuv: Vec<u8>,
    yuv_done: u32,
}

impl Default for Pvr {
    fn default() -> Self {
        Self::new()
    }
}

impl Pvr {
    pub fn new() -> Self {
        let mut registers = Registers([0; REGISTERS]);
        for (offset, value) in [
            (reg::ID, 0x17FD_11DB),
            (reg::REVISION, 0x11),
            (reg::SOFT_RESET, 7),
            (reg::LINE_INTERRUPT, 0x031D_0000),
            (reg::PICTURE_INTERRUPT, 0x0008_0104),
            (reg::SYNC_LOAD, 0x0106_0359),
            (reg::SYNC_BLANK, 0x0008_0104),
            (reg::VIDEO_CONTROL, 0x0108),
            (reg::SCALER, 0x0400),
            (reg::ALPHA_LIMIT, 0xFF),
            (reg::COLOR_MOST, u32::MAX),
        ] {
            registers.set(offset, value);
        }
        Self {
            registers,
            vram: Vram::new(),
            tiles: Tiles::new(),
            finished_lists: 0,
            renderer: Renderer::new(),
            line: 0,
            line_since: 0,
            field: 0,
            yuv: Vec::new(),
            yuv_done: 0,
        }
    }

    /// Goes through waiting input for the tiles.
    pub fn sort_tiles(&mut self) {
        if self.tiles.is_idle() {
            return;
        }
        self.make_way_for_tiles();
        let (registers, vram) = (&mut self.registers, &mut self.vram);
        self.tiles.work(registers, vram, &mut self.renderer);
    }

    /// Begins with new lists for the tiles.
    pub fn start_tiles(&mut self) {
        self.make_way_for_tiles();
        self.tiles.start(&mut self.registers, &mut self.vram);
    }

    /// What the tiles write comes behind a picture that was begun before.
    fn make_way_for_tiles(&mut self) {
        if self.renderer.is_idle() {
            return;
        }
        let areas = self.tiles.areas(&self.registers);
        for (place, size) in areas {
            self.renderer.make_way(place, size, &mut self.vram);
        }
    }

    /// See `Bus::mend_times`.
    pub fn mend_times(&mut self, clock: u64) {
        // No passage of the beam takes as long as a second.
        if clock
            .checked_sub(self.line_since)
            .is_none_or(|time| time > CLOCK)
        {
            self.line_since = clock;
        }
    }

    pub fn field(&self) -> u32 {
        self.field
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("registers", &mut self.registers);
        codec.field("tiles", &mut self.tiles);
        codec.field("lists", &mut self.finished_lists);
        codec.field("line", &mut self.line);
        codec.field("line since", &mut self.line_since);
        codec.field("field", &mut self.field);
        codec.field("yuv done", &mut self.yuv_done);
        // At most one piece waits.
        let mut size = self.yuv.len() as u32;
        codec.field("yuv size", &mut size);
        let mut piece = [0; 512];
        piece[..self.yuv.len()].copy_from_slice(&self.yuv);
        codec.bytes(&mut piece);
        if codec.is_loading() {
            self.yuv.clear();
            self.yuv.extend(&piece[..size.min(511) as usize]);
            self.line &= 0x3FF;
            self.field &= 1;
        }
    }

    /// 32 bytes of a film: blocks of 16x16 dots, colours first.
    pub fn take_yuv(&mut self, block: &[u8; 32]) {
        self.yuv.extend(block);
        let control = self.registers.get(reg::YUV_CONTROL);
        let has_all_colors = control >> 24 & 1 != 0;
        let size = if has_all_colors { 512 } else { 384 };
        if self.yuv.len() < size {
            return;
        }
        let (wide, high) = ((control & 63) + 1, (control >> 8 & 63) + 1);
        let (column, row) = (self.yuv_done % wide, self.yuv_done / wide);
        // Either one picture, or one texture of 16x16 for each piece.
        let (start, stride) = if control >> 16 & 1 == 0 {
            ((row * wide * 16 + column) * 32, wide * 32)
        } else {
            (self.yuv_done * 512, 32)
        };
        let base = self.registers.get(reg::YUV_BASE) & 0x00FF_FFF8;
        let place = (base + start) & 0x7F_FFFF;
        self.renderer.make_way(place, 16 * stride, &mut self.vram);
        let (colors, light) = self.yuv.split_at(size - 256);
        let (blue, red) = colors.split_at(colors.len() / 2);
        for y in 0..16 {
            for x in 0..8 {
                let color = x + 8 * if has_all_colors { y } else { y / 2 };
                // Light comes in four blocks of 8x8.
                let light_at = |x: usize| light[(y / 8 * 2 + x / 8) * 64 + y % 8 * 8 + x % 8];
                let dots = [
                    blue[color],
                    light_at(2 * x),
                    red[color],
                    light_at(2 * x + 1),
                ];
                let at = base + start + y as u32 * stride + x as u32 * 4;
                self.vram.write(at & 0x7F_FFFF, 4, u32::from_le_bytes(dots));
            }
        }
        self.yuv.clear();
        self.yuv_done += 1;
        self.registers.set(reg::YUV_COUNT, self.yuv_done);
        if self.yuv_done >= wide * high {
            self.yuv_done = 0;
            self.finished_lists |= 1 << normal::YUV_DONE;
        }
    }
}

impl Pvr {
    /// The line that the beam is on. After the last one until the next passage begins.
    fn line_now(&self, now: u64) -> u32 {
        if self.line >= self.registers.lines() {
            return self.line;
        }
        let line = self.registers.line_at(now - self.line_since);
        line.clamp(self.line, self.registers.lines())
    }

    /// When the next line begins. The first one begins with an event.
    fn line_ends_at(&self, now: u64) -> u64 {
        self.line_since + self.registers.time_of(self.line_now(now) + 1)
    }
}

impl Bus {
    /// When the register changes by itself.
    pub fn pvr_changes_at(&self, offset: u32, now: u64) -> u64 {
        if offset == reg::SYNC_STATUS {
            self.pvr.line_ends_at(now)
        } else {
            u64::MAX
        }
    }

    pub fn read_pvr(&mut self, offset: u32) -> u32 {
        match offset {
            reg::SYNC_STATUS => {
                let registers = &self.pvr.registers;
                let blank = registers.get(reg::SYNC_BLANK);
                let (from, to) = (blank & 0x3FF, blank >> 16 & 0x3FF);
                let line = self.pvr.line_now(self.now);
                let is_blank = if from <= to {
                    (from..to).contains(&line)
                } else {
                    line >= from || line < to
                };
                line | self.pvr.field << 10 | u32::from(is_blank) << 13
            }
            reg::LISTS_LIMIT..=reg::DATA_NEXT | reg::TILE_POINTERS..0x1000 => {
                self.pvr.sort_tiles();
                self.pvr.registers.get(offset)
            }
            _ => self.pvr.registers.get(offset),
        }
    }

    pub fn write_pvr(&mut self, offset: u32, value: u32) {
        match offset {
            // The chip's own notes, which programs can only read.
            reg::ID | reg::REVISION | reg::SYNC_STATUS => return,
            reg::LISTS_NEXT | reg::DATA_NEXT | reg::TILE_POINTERS..0x1000 => return,
            // Everything about lists counts from here on only.
            reg::LISTS_BASE..=reg::LISTS_CONTROL | reg::LISTS_FIRST | reg::SOFT_RESET => {
                self.pvr.sort_tiles();
            }
            _ => {}
        }
        let sets_beam = matches!(
            offset,
            reg::SYNC_LOAD
                | reg::SYNC_CONTROL
                | reg::SYNC_BLANK
                | reg::SHOW_CONTROL
                | reg::PICTURE_INTERRUPT
                | reg::LINE_INTERRUPT
        );
        if sets_beam && value != self.pvr.registers.get(offset) {
            // The beam goes on from the line where it is.
            let line = self.pvr.line_now(self.now);
            let begun = self.pvr.line_since + self.pvr.registers.time_of(line);
            let part = self.now.saturating_sub(begun);
            self.pvr.registers.set(offset, value);
            self.pvr.line = line;
            self.pvr.line_since = self
                .now
                .saturating_sub(self.pvr.registers.time_of(line) + part);
            self.plan_line(self.now);
        }
        self.pvr.registers.set(offset, value);
        match offset {
            reg::START => self.start_picture(),
            reg::LISTS_START if value >> 31 != 0 => {
                self.pvr.sort_tiles();
                self.pvr.start_tiles();
            }
            reg::LISTS_GO_ON if value >> 31 != 0 => {
                self.pvr.sort_tiles();
                let pvr = &mut self.pvr;
                pvr.make_way_for_tiles();
                pvr.tiles.go_on(&mut pvr.registers, &mut pvr.vram);
            }
            reg::YUV_BASE => {
                self.pvr.yuv.clear();
                self.pvr.yuv_done = 0;
                self.pvr.registers.set(reg::YUV_COUNT, 0);
            }
            _ => {}
        }
    }

    /// Something may have come to the end of a list.
    pub fn watch_lists(&mut self) {
        if self.pvr.tiles.is_full() {
            // Not before: this runs for every 32 bytes, and to ask for the time takes longer.
            let start = self.profile.start();
            self.pvr.sort_tiles();
            self.profile.stop(crate::profile::Unit::Tiles, start);
        }
        let finished = std::mem::take(&mut self.pvr.tiles.finished);
        if finished != 0 {
            self.pvr.finished_lists |= finished;
        }
        if self.pvr.finished_lists != 0 && self.due[Event::Lists as usize] == u64::MAX {
            self.schedule(Event::Lists, self.now + 4000);
        }
    }

    /// Somebody wants to read or change bytes in video memory: makes sure that all
    /// lists are there, and the picture if that is what it is about.
    #[inline(always)]
    pub fn settle_pictures(&mut self, place: u32, size: u32) {
        self.pvr.sort_tiles();
        if self.pvr.renderer.covers(place, size) {
            self.finish_picture();
        }
    }

    pub fn finish_picture(&mut self) {
        let start = self.profile.start();
        self.pvr.renderer.finish(&mut self.pvr.vram);
        self.profile.stop(crate::profile::Unit::Draw, start);
    }

    fn start_picture(&mut self) {
        let start = self.profile.start();
        self.pvr.sort_tiles();
        self.profile.stop(crate::profile::Unit::Tiles, start);
        self.finish_picture();
        let start = self.profile.start();
        let tiles = self
            .pvr
            .renderer
            .begin(&self.pvr.registers, &mut self.pvr.vram);
        self.profile.stop(crate::profile::Unit::Prepare, start);
        self.profile.pictures += 1;
        // Roughly: 32x32 dots, some of them more than once, at 100 MHz.
        self.schedule(
            Event::PictureDone,
            self.now + 80_000 + u64::from(tiles) * 6_000,
        );
    }

    /// Starts the beam.
    pub fn start_video(&mut self) {
        self.due[Event::Line as usize] = 0;
        self.pvr.line = self.pvr.registers.lines();
    }

    /// The beam comes to a line where something happens. True where a picture ends.
    pub fn begin_line(&mut self, time: u64) -> bool {
        if self.pvr.line_now(time) >= self.pvr.registers.lines() {
            self.pvr.line = 0;
            self.pvr.field = u32::from(self.pvr.registers.is_interlaced()) & !self.pvr.field;
            self.pvr.line_since = time;
        } else {
            self.pvr.line = self.pvr.line_now(time);
        }
        let registers = &self.pvr.registers;
        let line = self.pvr.line;
        let interrupts = registers.get(reg::PICTURE_INTERRUPT);
        let at_line = registers.get(reg::LINE_INTERRUPT);
        let is_end = line == registers.last_line();
        let wanted = at_line & 0x3FF;
        let is_wanted = match at_line >> 12 & 3 {
            0 => line == wanted,
            1 => wanted != 0 && line.is_multiple_of(wanted),
            _ => true,
        };
        self.plan_line(time);
        if line == interrupts & 0x3FF {
            self.interrupt(normal::PICTURE_ENDS);
        }
        if line == interrupts >> 16 & 0x3FF {
            self.interrupt(normal::PICTURE_BEGINS);
        }
        if is_wanted {
            self.interrupt(normal::LINE);
        }
        is_end
    }

    fn plan_line(&mut self, now: u64) {
        let pvr = &self.pvr;
        let next = pvr.registers.next_line(pvr.line);
        let time = pvr.line_since + pvr.registers.time_of(next);
        self.schedule(Event::Line, time.max(now + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings from the manual's table (§3.5.1): 240 lines, 480 lines, and a monitor.
    #[test]
    fn televisions_have_their_own_pace() {
        let modes = [
            (0x0106_0359, 0x140, 0, 59.83, false),
            (0x020C_0359, 0x150, 0, 60.05, false),
            (0x0138_035F, 0x180, 0, 49.92, true),
            (0x0270_035F, 0x190, 0, 50.08, true),
            (0x020C_0359, 0x100, 1 << 23, 59.94, false),
        ];
        for (load, control, show, rate, is_pal) in modes {
            let mut registers = Registers([0; REGISTERS]);
            registers.set(reg::SYNC_LOAD, load);
            registers.set(reg::SYNC_CONTROL, control);
            registers.set(reg::SHOW_CONTROL, show);
            assert!((registers.frame_rate() - rate).abs() < 0.01, "{load:X}");
            assert_eq!(registers.is_pal(), is_pal);
        }
    }

    #[test]
    fn the_beam_is_where_the_time_says() {
        let mut registers = Registers([0; REGISTERS]);
        for (dots, fast) in [(857, 0), (857, 1 << 23), (863, 0), (0, 1 << 23), (1023, 0)] {
            registers.set(reg::SYNC_LOAD, 524 << 16 | dots);
            registers.set(reg::SHOW_CONTROL, fast);
            for line in 0..525 {
                let (begin, end) = (registers.time_of(line), registers.time_of(line + 1));
                for time in [begin, begin + 1, (begin + end) / 2, end - 1] {
                    assert_eq!(registers.line_at(time), line, "{dots} dots, time {time}");
                }
            }
        }
    }
}
