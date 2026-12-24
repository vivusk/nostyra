//! The picture unit (2C02, 2C07): its state and how it moves through a frame.
//!
//! Time is counted in dots from the start of the line after the last visible one, where the
//! console's frames begin. The PPU runs only when something looks at it or changes it, up to
//! the dot at which that happens: [`Ppu::advance`]. A stretch of picture that nothing
//! disturbs is done line by line (`ppu_lines`), the rest dot by dot (`ppu_dots`); both give
//! the same result.

use crate::banks::{Banks, EXTRA_RAM_PAGE, FILL_PAGE, FIRST_CHR_PAGE};
use crate::cartridge::Region;
use crate::ppu_address_rises::Rises;
use crate::ppu_line_cache::{Drawn, LineCache};
use crate::ppu_sprites::{SpriteRows, Sprites};
use crate::ppu_tile_source::Source;

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 240;
/// Dots per scanline.
pub const LINE: i32 = 341;

pub const PAGE: usize = 0x400;

/// Bits of the control register.
pub const STEP_DOWN: u8 = 0x04;
pub const SPRITE_TABLE: u8 = 0x08;
pub const BACKGROUND_TABLE: u8 = 0x10;
pub const TALL_SPRITES: u8 = 0x20;
pub const NMI_ON: u8 = 0x80;

/// Bits of the mask register.
pub const GREY: u8 = 0x01;
pub const BACKGROUND_LEFT: u8 = 0x02;
pub const SPRITES_LEFT: u8 = 0x04;
pub const SHOW_BACKGROUND: u8 = 0x08;
pub const SHOW_SPRITES: u8 = 0x10;
pub const RENDERING: u8 = SHOW_BACKGROUND | SHOW_SPRITES;

/// The background shift registers, for lines drawn dot by dot.
#[derive(Default)]
pub struct Shifters {
    pub low: u16,
    pub high: u16,
    pub palette_low: u16,
    pub palette_high: u16,
    pub tile: u8,
    pub attribute: u8,
    pub pattern_low: u8,
}

pub struct Ppu {
    /// Everything the PPU's address lines reach, in pages of 1 KiB (see `banks`).
    pub(crate) memory: Box<[u8]>,
    /// Where writable CHR starts; nametables and the MMC5's memory are writable, too.
    pub(crate) chr_ram_start: usize,
    /// Where it ends and the last page starts: what is read if nothing answers.
    pub(crate) chr_ram_end: usize,
    /// Offsets in `memory` of the pattern banks and nametables.
    pub(crate) chr: [u32; 8],
    pub(crate) sprite_chr: [u32; 8],
    pub(crate) nametables: [u32; 4],
    pub(crate) source: Source,
    /// Which bank each half of the pattern memory shows, if fetching tiles decides it.
    pub(crate) latches: [u8; 2],

    pub(crate) palette: [u8; 32],
    pub(crate) oam: [u8; 256],
    pub(crate) oam_address: u8,
    pub(crate) control: u8,
    pub(crate) mask: u8,
    pub(crate) vblank: bool,
    pub(crate) sprite_hit: bool,
    pub(crate) sprite_overflow: bool,
    /// The scroll registers under their usual names: current and next VRAM address, fine X,
    /// and which half of an address is written next.
    pub(crate) v: u16,
    pub(crate) t: u16,
    pub(crate) fine_x: u8,
    pub(crate) second_write: bool,
    pub(crate) read_buffer: u8,
    /// The last value on the bus to the CPU.
    pub(crate) bus: u8,

    /// Everything before this dot is done.
    pub(crate) pos: i32,
    /// First dot of the line `pos` is in.
    pub(crate) line_start: i32,
    /// Until here there is nothing to do.
    pub(crate) quiet_until: i32,
    /// First dot of the line before the picture.
    pub(crate) pre_render: i32,
    pub(crate) frame_dots: i32,
    /// The dot after which the vertical blank begins for programs.
    pub(crate) vblank_at: i32,
    /// NTSC only: every other frame is a dot shorter.
    pub(crate) skips_dots: bool,
    pub(crate) odd_frame: bool,
    pub(crate) suppress_vblank: bool,

    pub(crate) shifters: Shifters,
    /// `v` when the first two tiles of the next line were fetched, if nothing has changed
    /// since: then the line need not be drawn dot by dot.
    pub(crate) line_v: Option<u16>,
    pub(crate) sprites: Sprites,
    pub(crate) sprite_rows: SpriteRows,
    /// When sprite 0 will hit the background if nothing changes, once asked for.
    pub(crate) next_hit: Option<i32>,
    pub(crate) rises: Rises,

    /// Whether the frontend wants this frame.
    pub(crate) render: bool,
    pub(crate) pixels: Box<[u32]>,
    /// What the lines in `pixels` show, if it is only background.
    pub(crate) drawn: [Option<Drawn>; HEIGHT],
    pub(crate) cache: LineCache,
    /// Draw every line dot by dot.
    #[cfg(test)]
    pub(crate) only_dots: bool,
}

impl Ppu {
    pub fn new(chr: &[u8], chr_ram: usize, region: Region) -> Self {
        let chr_start = FIRST_CHR_PAGE as usize * PAGE;
        let chr_ram_start = chr_start + chr.len().next_multiple_of(PAGE);
        let chr_ram_end = chr_ram_start + chr_ram.next_multiple_of(PAGE);
        let mut memory = vec![0; chr_ram_end + PAGE].into_boxed_slice();
        memory[chr_start..][..chr.len()].copy_from_slice(chr);
        // The low half of the address shares its lines with the data and stays on them.
        for (address, byte) in memory[chr_ram_end..].iter_mut().enumerate() {
            *byte = address as u8;
        }
        // Dendy consoles begin their vertical blank late, so that games have as much time
        // from there to the picture as on NTSC.
        let (lines, vblank_line) = match region {
            Region::Ntsc => (262, 1),
            Region::Pal => (312, 1),
            Region::Dendy => (312, 51),
        };
        Self {
            cache: LineCache::new(memory.len() / PAGE, region != Region::Ntsc),
            memory,
            chr_ram_start,
            chr_ram_end,
            chr: [0; 8],
            sprite_chr: [0; 8],
            nametables: [0; 4],
            source: Source::Plain,
            latches: [1; 2],
            palette: [0; 32],
            oam: [0; 256],
            oam_address: 0,
            control: 0,
            mask: 0,
            vblank: false,
            sprite_hit: false,
            sprite_overflow: false,
            v: 0,
            t: 0,
            fine_x: 0,
            second_write: false,
            read_buffer: 0,
            bus: 0,
            pos: 0,
            line_start: 0,
            quiet_until: 0,
            pre_render: (lines - HEIGHT as i32 - 1) * LINE,
            frame_dots: lines * LINE,
            vblank_at: vblank_line * LINE + 1,
            skips_dots: region == Region::Ntsc,
            odd_frame: false,
            suppress_vblank: false,
            shifters: Shifters::default(),
            line_v: None,
            sprites: Sprites::default(),
            sprite_rows: SpriteRows::default(),
            next_hit: None,
            rises: Rises::default(),
            render: true,
            pixels: vec![0; WIDTH * HEIGHT].into_boxed_slice(),
            drawn: [None; HEIGHT],
            #[cfg(test)]
            only_dots: false,
        }
    }

    /// The reset line. Memory survives.
    pub fn reset(&mut self) {
        (self.control, self.mask) = (0, 0);
        (self.t, self.fine_x, self.second_write) = (0, 0, false);
        self.read_buffer = 0;
        self.odd_frame = false;
        self.line_v = None;
        self.next_hit = None;
        self.cache.recolor(&self.palette, self.mask);
    }

    #[inline(always)]
    pub(crate) fn rendering(&self) -> bool {
        self.mask & RENDERING != 0
    }

    /// Something the picture is made from is about to change at `pos`.
    #[inline(always)]
    pub(crate) fn before_change(&mut self) {
        if self.line_v.is_some() {
            self.rebuild_shifters();
        }
        self.count_rises(self.pos);
        self.next_hit = None;
    }

    /// Whether the board shows the PPU something else than before.
    pub fn sees_other_banks(&self, banks: &Banks) -> bool {
        let differ = |pages: &[u32], offsets: &[u32]| {
            pages
                .iter()
                .zip(offsets)
                .any(|(page, offset)| page * PAGE as u32 != *offset)
        };
        banks.source != self.source
            || !self.source.latched() && differ(&banks.chr, &self.chr)
            || differ(&banks.nametables, &self.nametables)
            || !self.source.latched() && differ(&banks.sprite_chr, &self.sprite_chr)
    }

    pub fn install(&mut self, banks: &Banks) {
        self.before_change();
        // The last page stands for everything that is not there.
        let last = (self.memory.len() / PAGE) as u32 - 1;
        let offset = |page: u32| page.min(last) * PAGE as u32;
        self.chr = banks.chr.map(offset);
        self.sprite_chr = banks.sprite_chr.map(offset);
        self.nametables = banks.nametables.map(offset);
        self.source = banks.source;
        self.show_latched_banks();
    }

    /// Whether the line at `line_start` has the PPU fetch tiles.
    #[inline(always)]
    pub(crate) fn picture_line(&self) -> Option<usize> {
        let line = (self.line_start - self.pre_render) / LINE - 1;
        usize::try_from(line).ok()
    }

    /// Does everything before the dot `until`, which counts from the start of the frame and
    /// is not after its end. True if this frame turned out to be a dot shorter: everything
    /// after the line before the picture then comes a dot earlier.
    pub fn advance(&mut self, until: i32) -> bool {
        if until <= self.quiet_until {
            return false;
        }
        let mut shortened = false;
        while self.pos < until {
            if self.pos < self.pre_render {
                self.advance_blank(until);
                continue;
            }
            let end = (self.line_start + LINE).min(until);
            if self.line_start == self.pre_render {
                if self.pos <= self.line_start + 1 && end > self.line_start + 1 {
                    (self.vblank, self.sprite_hit, self.sprite_overflow) = (false, false, false);
                }
                shortened |= self.shorten_frame(end);
            }
            if self.rendering() {
                self.run_dots(end);
            } else {
                self.idle_dots(end);
            }
            self.pos = self.pos.max(end);
            if self.pos >= self.line_start + LINE {
                self.line_start += LINE;
            }
        }
        shortened
    }

    fn advance_blank(&mut self, until: i32) {
        if self.pos <= self.vblank_at && until > self.vblank_at {
            self.vblank = !self.suppress_vblank;
            self.suppress_vblank = false;
            self.next_hit = None;
        }
        self.pos = until.min(self.pre_render);
        self.line_start = self.pos / LINE * LINE;
        if self.pos > self.vblank_at {
            self.quiet_until = self.pre_render;
        }
    }

    /// With rendering on, odd frames leave out the last dot before the picture.
    fn shorten_frame(&mut self, end: i32) -> bool {
        self.skips_dots && self.odd_frame && self.rendering() && self.may_shorten_before(end)
    }

    /// Whether the dot at which that is decided is still to come, but before `dot`.
    #[inline(always)]
    pub(crate) fn may_shorten_before(&self, dot: i32) -> bool {
        const DECIDED: i32 = 338;
        let at = self.pre_render + DECIDED;
        self.pos <= at && dot > at
    }

    /// The end of the frame: `pos` starts again.
    pub fn finish_frame(&mut self) {
        self.count_rises(self.frame_dots);
        self.odd_frame = !self.odd_frame;
        self.start_frame();
    }

    pub(crate) fn start_frame(&mut self) {
        self.pos = 0;
        self.line_start = 0;
        self.quiet_until = 0;
        self.line_v = None;
        // The last line fetched some for the line after the picture.
        self.sprites.clear();
        self.next_hit = None;
        self.rises.start_frame();
    }

    /// Dots without rendering: the picture shows one colour.
    fn idle_dots(&mut self, end: i32) {
        self.line_v = None;
        self.shifters = Shifters::default();
        self.sprites.clear();
        let Some(line) = self.picture_line().filter(|_| self.render) else {
            return;
        };
        let from = (self.pos - self.line_start - 1).max(0) as usize;
        let to = (end - self.line_start - 1).clamp(0, WIDTH as i32) as usize;
        if from < to {
            self.drawn[line] = None;
            // The PPU shows the colour its address points at.
            let entry = if self.v & 0x3F00 == 0x3F00 {
                self.v & 0x1F
            } else {
                0
            };
            let color = self.cache.color(usize::from(entry));
            self.pixels[line * WIDTH..][from..to].fill(color);
        }
    }

    #[inline(always)]
    pub(crate) fn byte(&self, offset: usize) -> u8 {
        self.memory.get(offset).copied().unwrap_or(0)
    }

    /// The memory offset of an address below 0x3F00.
    #[inline(always)]
    pub(crate) fn offset(&self, address: u16) -> usize {
        let inside = usize::from(address) % PAGE;
        let bank = usize::from(address >> 10);
        if address & 0x2000 != 0 {
            self.nametables[bank & 3] as usize + inside
        } else {
            self.chr[bank & 7] as usize + inside
        }
    }

    pub(crate) fn write_memory(&mut self, address: u16, value: u8) {
        let offset = self.offset(address);
        let writable = offset < FIRST_CHR_PAGE as usize * PAGE
            || (self.chr_ram_start..self.chr_ram_end).contains(&offset);
        if !writable {
            return;
        }
        if let Some(byte) = self.memory.get_mut(offset) {
            if *byte != value {
                *byte = value;
                self.cache.memory_changed(offset);
            }
        }
    }

    /// The MMC5's own kilobyte of RAM and its page that repeats one tile.
    pub fn extra_ram(&mut self) -> &mut [u8] {
        &mut self.memory[EXTRA_RAM_PAGE as usize * PAGE..][..PAGE]
    }

    pub fn write_extra_ram(&mut self, at: usize, value: u8) {
        self.before_change();
        self.memory[EXTRA_RAM_PAGE as usize * PAGE + at] = value;
        self.cache
            .memory_changed(EXTRA_RAM_PAGE as usize * PAGE + at);
    }

    pub fn fill_nametable(&mut self, tile: u8, attribute: u8) {
        self.before_change();
        let start = FILL_PAGE as usize * PAGE;
        let page = &mut self.memory[start..][..PAGE];
        page[..0x3C0].fill(tile);
        page[0x3C0..].fill(attribute * 0x55);
        self.cache.page_changed(FILL_PAGE as usize);
    }

    /// Nametables that belong to the console or a four-screen cartridge.
    pub(crate) fn own_nametables(&mut self) -> &mut [u8] {
        &mut self.memory[..FIRST_CHR_PAGE as usize * PAGE]
    }

    pub(crate) fn chr_ram(&mut self) -> &mut [u8] {
        &mut self.memory[self.chr_ram_start..self.chr_ram_end]
    }
}

/// Moves `v` on by `tiles` to the right, into the nametable next to it if need be.
#[inline(always)]
pub(crate) fn step_x(v: u16, tiles: u16) -> u16 {
    let x = (v & 0x1F | v >> 5 & 0x20) + tiles;
    v & !0x041F | x & 0x1F | (x & 0x20) << 5
}

/// Moves `v` down a line.
#[inline(always)]
pub(crate) fn step_y(v: u16) -> u16 {
    if v & 0x7000 != 0x7000 {
        return v + 0x1000;
    }
    let v = v & 0x0FFF;
    match v >> 5 & 0x1F {
        29 => v & !0x03E0 ^ 0x0800,
        31 => v & !0x03E0,
        _ => v + 0x20,
    }
}

/// `v` with the bits that come from `t` at the start of each line, and of the picture.
#[inline(always)]
pub(crate) fn copy_x(v: u16, t: u16) -> u16 {
    v & !0x041F | t & 0x041F
}

#[inline(always)]
pub(crate) fn copy_y(v: u16, t: u16) -> u16 {
    v & 0x041F | t & !0x041F
}
