//! The picture chip: registers and memory. `ppu_timing` knows where the beam is,
//! `ppu_line` draws.
//!
//! Nothing happens while the program leaves the chip alone. Lines are drawn when something
//! they are made from is about to change, or when the frame ends.

use crate::ppu_line::{Change, NO_WINDOW};
use crate::ppu_reuse::DrawnLines;
use crate::ppu_sprites::SpriteRows;
use crate::ppu_timing::Beam;

pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 144;
pub const VRAM_BANK: usize = 0x2000;
/// The four shades of the Game Boy.
const SHADES: [u32; 4] = [0xFF_FFFF, 0xAA_AAAA, 0x55_5555, 0x00_0000];
/// Colour number for the Game Boy's switched-off background: no palette can change it.
pub const BLANK: u8 = 28;

// Bits of LCDC.
pub const BACKGROUND_ON: u8 = 0x01;
pub const SPRITES_ON: u8 = 0x02;
pub const TALL_SPRITES: u8 = 0x04;
pub const BACKGROUND_MAP: u8 = 0x08;
pub const LOW_TILES: u8 = 0x10;
pub const WINDOW_ON: u8 = 0x20;
pub const WINDOW_MAP: u8 = 0x40;
pub const LCD_ON: u8 = 0x80;

pub struct Ppu {
    pub vram: Box<[u8; 2 * VRAM_BANK]>,
    pub oam: [u8; 160],
    /// Running as a Game Boy Color.
    pub color: bool,
    pub lcdc: u8,
    /// The interrupt sources, bits 3 to 6.
    pub stat: u8,
    pub scy: u8,
    pub scx: u8,
    pub lyc: u8,
    pub bgp: u8,
    pub obp: [u8; 2],
    pub wy: u8,
    pub wx: u8,
    pub vram_bank: u8,
    /// Colour palettes, background then sprites, and their address registers.
    pub palettes: [[u8; 64]; 2],
    pub palette_address: [u8; 2],
    /// Sprites further left win, as on the Game Boy, instead of those listed first.
    pub left_wins: bool,

    pub beam: Beam,

    /// First line that is not complete, and how much of it is there.
    pub next_line: u8,
    pub next_x: u8,
    /// The window's own line counter, and whether it was seen on the current line.
    pub window_line: u8,
    /// WX when the window began on this line.
    pub window_x: u8,
    /// Lowest bits of SCX at the beginning of this line.
    pub line_scroll: u8,
    pub window_seen: bool,
    /// The line WY names has passed.
    pub window_reached: bool,
    /// The panel stays white until the first full frame after switching on.
    pub warming_up: bool,
    /// The processor runs at double speed.
    pub fast: bool,

    /// Not part of the state: what is drawn, and shortcuts to it.
    pub drawing: bool,
    /// The panel turned white while nothing was drawn.
    pub turned_white: bool,
    pub pixels: Vec<u32>,
    pub rgb: [u32; 64],
    pub sprites: SpriteRows,
    pub drawn: DrawnLines,
}

/// How far the chip has got: all that a look at it can change.
#[derive(Clone, Copy)]
pub struct Position {
    beam: Beam,
    line: (u8, u8),
    window: (u8, u8, bool, bool),
    line_scroll: u8,
    warming_up: bool,
}

impl Ppu {
    pub fn new(color: bool) -> Self {
        let mut ppu = Self {
            vram: Box::new([0; 2 * VRAM_BANK]),
            oam: [0; 160],
            color,
            lcdc: 0,
            stat: 0,
            scy: 0,
            scx: 0,
            lyc: 0,
            bgp: 0,
            obp: [0; 2],
            wy: 0,
            wx: 0,
            vram_bank: 0,
            palettes: [[0xFF; 64]; 2],
            palette_address: [0; 2],
            left_wins: !color,
            beam: Beam::default(),
            next_line: 0,
            next_x: 0,
            window_line: 0,
            window_x: NO_WINDOW,
            line_scroll: 0,
            window_seen: false,
            window_reached: false,
            warming_up: false,
            fast: false,
            drawing: true,
            turned_white: false,
            pixels: vec![SHADES[0]; WIDTH * HEIGHT],
            rgb: [SHADES[0]; 64],
            sprites: SpriteRows::default(),
            drawn: DrawnLines::default(),
        };
        ppu.refresh_colors();
        ppu
    }

    pub fn position(&self) -> Position {
        Position {
            beam: self.beam,
            line: (self.next_line, self.next_x),
            window: (
                self.window_line,
                self.window_x,
                self.window_seen,
                self.window_reached,
            ),
            line_scroll: self.line_scroll,
            warming_up: self.warming_up,
        }
    }

    pub fn set_position(&mut self, position: Position) {
        self.beam = position.beam;
        (self.next_line, self.next_x) = position.line;
        (
            self.window_line,
            self.window_x,
            self.window_seen,
            self.window_reached,
        ) = position.window;
        self.line_scroll = position.line_scroll;
        self.warming_up = position.warming_up;
    }

    /// Works out all colours again from the registers.
    pub fn refresh_colors(&mut self) {
        self.rgb = [SHADES[0]; 64];
        if self.color {
            for side in 0..2 {
                for index in 0..32 {
                    self.refresh_color(side, index);
                }
            }
        } else {
            for (at, palette) in [(0, self.bgp), (32, self.obp[0]), (36, self.obp[1])] {
                for color in 0..4 {
                    self.rgb[at + color] = SHADES[usize::from(palette >> (2 * color) & 3)];
                }
            }
        }
        self.drawn.colors_changed();
    }

    fn refresh_color(&mut self, side: usize, index: usize) {
        let [low, high] = [0, 1].map(|i| u32::from(self.palettes[side][2 * index + i]));
        let value = low | high << 8;
        let channel = |shift: u32| {
            let five = value >> shift & 0x1F;
            five << 3 | five >> 2
        };
        let rgb = channel(0) << 16 | channel(5) << 8 | channel(10);
        let slot = &mut self.rgb[32 * side + index];
        if *slot != rgb {
            *slot = rgb;
            self.drawn.colors_changed();
        }
    }

    pub fn write_palette(&mut self, side: usize, value: u8, clock: u64) {
        let address = self.palette_address[side];
        let at = usize::from(address & 0x3F);
        if self.are_palettes_free(clock) && self.palettes[side][at] != value {
            self.catch_up(clock, Change::Pixels);
            self.palettes[side][at] = value;
            self.refresh_color(side, at / 2);
        }
        if address & 0x80 != 0 {
            self.palette_address[side] = 0x80 | (address + 1) & 0x3F;
        }
    }

    pub fn read_palette(&mut self, side: usize, clock: u64) -> u8 {
        if self.are_palettes_free(clock) {
            self.palettes[side][usize::from(self.palette_address[side] & 0x3F)]
        } else {
            0xFF
        }
    }

    fn vram_at(&self, address: u16) -> usize {
        usize::from(self.vram_bank & 1) * VRAM_BANK + usize::from(address & 0x1FFF)
    }

    pub fn read_vram(&mut self, address: u16, clock: u64) -> u8 {
        if self.is_video_memory_free(clock) {
            self.vram[self.vram_at(address)]
        } else {
            0xFF
        }
    }

    pub fn write_vram(&mut self, address: u16, value: u8, clock: u64) {
        if self.is_video_memory_writable(clock) {
            self.store_vram(address, value, clock);
        }
    }

    /// Writes without asking whether the chip is busy, as its own copy unit does.
    pub fn store_vram(&mut self, address: u16, value: u8, clock: u64) {
        let at = self.vram_at(address);
        if self.vram[at] != value {
            self.catch_up(clock, Change::Tiles);
            self.vram[at] = value;
            self.drawn.vram_changed();
        }
    }

    pub fn read_oam(&mut self, address: u16, clock: u64) -> u8 {
        // Behind the sprites nothing is connected.
        let value = self.oam.get(usize::from(address & 0xFF)).copied();
        if self.is_oam_free(clock) {
            value.unwrap_or(0)
        } else {
            0xFF
        }
    }

    pub fn write_oam(&mut self, address: u16, value: u8, clock: u64) {
        let at = usize::from(address & 0xFF);
        if at < self.oam.len() && self.oam[at] != value && self.is_oam_writable(clock) {
            self.before_change(clock, Change::Pixels);
            self.oam[at] = value;
            self.sprites.stale = true;
            self.after_change(clock);
        }
    }

    /// The copy unit replaces all sprites.
    pub fn store_oam(&mut self, sprites: &[u8; 160], clock: u64) {
        if self.oam != *sprites {
            self.before_change(clock, Change::Pixels);
            self.oam = *sprites;
            self.sprites.stale = true;
            self.after_change(clock);
        }
    }

    pub fn read(&mut self, register: u8, clock: u64) -> u8 {
        match register {
            0x40 => self.lcdc,
            0x41 => self.read_stat(clock),
            0x42 => self.scy,
            0x43 => self.scx,
            0x44 => self.read_ly(clock),
            0x45 => self.lyc,
            0x47 => self.bgp,
            0x48 | 0x49 => self.obp[usize::from(register - 0x48)],
            0x4A => self.wy,
            0x4B => self.wx,
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, register: u8, value: u8, clock: u64) {
        let slot = match register {
            0x40 => return self.write_lcdc(value, clock),
            0x41 => return self.write_stat(value & 0x78, clock),
            0x42 => &self.scy,
            0x43 => &self.scx,
            0x45 => &self.lyc,
            0x47 => &self.bgp,
            0x48 | 0x49 => &self.obp[usize::from(register - 0x48)],
            0x4A => &self.wy,
            0x4B => &self.wx,
            _ => return,
        };
        if *slot == value {
            return;
        }
        let change = match register {
            0x42 => Change::Scroll,
            0x43 => Change::Map,
            _ => Change::Pixels,
        };
        self.before_change(clock, change);
        match register {
            0x42 => self.scy = value,
            0x43 => self.scx = value,
            0x45 => self.lyc = value,
            0x47..=0x49 => {
                match register {
                    0x47 => self.bgp = value,
                    _ => self.obp[usize::from(register - 0x48)] = value,
                }
                if !self.color {
                    self.refresh_colors();
                }
            }
            0x4A => {
                self.wy = value;
                self.window_reached |= self.is_on() && self.beam.line == value;
            }
            _ => self.wx = value,
        }
        self.after_change(clock);
    }

    /// Everything up to now is drawn and timed with the old values.
    fn before_change(&mut self, clock: u64, change: Change) {
        self.catch_up(clock, change);
        self.settle(clock);
    }

    fn after_change(&mut self, clock: u64) {
        self.schedule(clock);
    }

    fn write_stat(&mut self, value: u8, clock: u64) {
        self.settle(clock);
        // On the Game Boy all sources are on for a moment, though the one for the search
        // only counts as that begins.
        if !self.color {
            self.stat = 0x78;
            self.refresh_level(clock);
        }
        self.stat = value;
        self.refresh_level(clock);
        self.schedule(clock);
    }

    fn write_lcdc(&mut self, value: u8, clock: u64) {
        let old = self.lcdc;
        if old == value {
            return;
        }
        let change = if (old ^ value) & (BACKGROUND_MAP | WINDOW_MAP) != 0 {
            Change::Map
        } else if (old ^ value) & LOW_TILES != 0 {
            Change::Tiles
        } else {
            Change::Pixels
        };
        self.before_change(clock, change);
        self.lcdc = value;
        self.sprites.stale |= (old ^ value) & TALL_SPRITES != 0;
        match (old & LCD_ON != 0, value & LCD_ON != 0) {
            (true, false) => {
                self.switch_off(clock);
                self.restart_picture();
                self.clear();
            }
            (false, true) => {
                self.switch_on(clock);
                self.warming_up = true;
            }
            _ => {}
        }
        self.after_change(clock);
    }

    pub fn is_on(&self) -> bool {
        self.lcdc & LCD_ON != 0
    }

    /// The panel shows white without a signal.
    fn clear(&mut self) {
        self.turned_white = !self.drawing;
        if self.drawing {
            self.pixels.fill(SHADES[0]);
            self.drawn.forget_all();
        }
    }

    /// A frame begins, to be drawn or skipped.
    pub fn begin_frame(&mut self, drawing: bool) {
        self.drawing = drawing;
        if drawing && self.turned_white {
            self.clear();
        }
    }
}
