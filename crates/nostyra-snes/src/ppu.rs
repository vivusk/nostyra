//! Picture unit state: video memory, decoded registers, output frame.

use crate::ppu_color::RgbPalette;
use crate::ppu_line::Scratch;
use crate::ppu_reuse::DrawnLines;
use crate::ppu_sprites::SpriteRows;

/// Widest line (hi-res modes); normal lines use the first half.
pub const MAX_WIDTH: usize = 512;
pub const MAX_LINES: usize = 239;
/// Layer numbers as the colour-math and window registers order them.
pub const OBJ: usize = 4;

#[derive(Clone, Copy, Default)]
pub struct Background {
    pub map_base: u16,
    /// Bit 0: two maps wide, bit 1: two maps tall.
    pub map_size: u8,
    pub tile_base: u16,
    pub big_tiles: bool,
    pub mosaic: bool,
    pub h_scroll: u16,
    pub v_scroll: u16,
}

#[derive(Clone, Copy, Default)]
pub struct Mode7 {
    pub settings: u8,
    pub a: i16,
    pub b: i16,
    pub c: i16,
    pub d: i16,
    pub center_x: u16,
    pub center_y: u16,
    pub h_scroll: u16,
    pub v_scroll: u16,
}

/// Window settings of one layer (or of colour math).
#[derive(Clone, Copy, Default)]
pub struct WindowRule {
    /// Bits: window 1 invert, window 1 on, window 2 invert, window 2 on.
    pub enable: u8,
    /// 0 OR, 1 AND, 2 XOR, 3 XNOR.
    pub logic: u8,
}

pub struct Ppu {
    pub vram: Box<[u8; 0x1_0000]>,
    pub oam: [u8; 544],
    /// Palette in the console's 15-bit BGR.
    pub palette: [u16; 256],

    pub blank: bool,
    pub brightness: u8,
    pub mode: u8,
    pub bg3_on_top: bool,
    pub backgrounds: [Background; 4],
    pub mode7: Mode7,
    pub mosaic_size: u8,
    pub obj_select: u8,
    pub main_layers: u8,
    pub sub_layers: u8,
    pub main_windowed: u8,
    pub sub_windowed: u8,
    pub window_edges: [u8; 4],
    /// BG1-4, sprites, colour.
    pub windows: [WindowRule; 6],
    pub math_control: u8,
    pub math_layers: u8,
    /// Fixed colour in 15-bit BGR.
    pub fixed_color: u16,
    pub display_settings: u8,

    pub vram_address: u16,
    pub vram_step: u8,
    pub vram_latch: u16,
    pub oam_address: u16,
    pub oam_reload: u16,
    pub oam_latch: u8,
    pub oam_rotate: bool,
    pub palette_address: u16,
    pub palette_latch: u8,
    pub scroll_latch: u8,
    pub scroll_latch_h: u8,
    pub mode7_latch: u8,
    pub h_counter: u16,
    pub v_counter: u16,
    pub counter_high: [bool; 2],
    pub counters_latched: bool,
    /// Sprite overflow flags, bits 6-7 of $213E.
    pub sprite_overflow: u8,
    pub odd_field: bool,
    pub in_vblank: bool,
    pub line: u16,

    pub pal: bool,
    /// Draw this frame; off while fast-forwarding.
    pub render: bool,
    /// Finished lines, always `MAX_WIDTH` apart.
    pub frame: Vec<u32>,
    /// Lines drawn 512 pixels wide this frame.
    pub wide_lines: [bool; MAX_LINES],
    pub sprite_rows: SpriteRows,
    pub drawn: DrawnLines,
    pub rgb: RgbPalette,
    pub scratch: Option<Box<Scratch>>,
}

impl Ppu {
    pub fn new(pal: bool) -> Self {
        Self {
            vram: Box::new([0; 0x1_0000]),
            oam: [0; 544],
            palette: [0; 256],
            blank: true,
            brightness: 0,
            mode: 0,
            bg3_on_top: false,
            backgrounds: Default::default(),
            mode7: Mode7::default(),
            mosaic_size: 1,
            obj_select: 0,
            main_layers: 0,
            sub_layers: 0,
            main_windowed: 0,
            sub_windowed: 0,
            window_edges: [0; 4],
            windows: Default::default(),
            math_control: 0,
            math_layers: 0,
            fixed_color: 0,
            display_settings: 0,
            vram_address: 0,
            vram_step: 0,
            vram_latch: 0,
            oam_address: 0,
            oam_reload: 0,
            oam_latch: 0,
            oam_rotate: false,
            palette_address: 0,
            palette_latch: 0,
            scroll_latch: 0,
            scroll_latch_h: 0,
            mode7_latch: 0,
            h_counter: 0,
            v_counter: 0,
            counter_high: [false; 2],
            counters_latched: false,
            sprite_overflow: 0,
            odd_field: false,
            in_vblank: false,
            line: 0,
            pal,
            render: true,
            frame: vec![0; MAX_WIDTH * MAX_LINES],
            wide_lines: [false; MAX_LINES],
            sprite_rows: SpriteRows::default(),
            drawn: DrawnLines::default(),
            rgb: RgbPalette::default(),
            scratch: None,
        }
    }

    /// Reset keeps the memories and clears the registers.
    pub fn reset(&mut self) {
        let old = std::mem::replace(self, Self::new(self.pal));
        self.vram = old.vram;
        self.oam = old.oam;
        self.palette = old.palette;
    }

    pub fn visible_lines(&self) -> u16 {
        if self.display_settings & 4 != 0 {
            239
        } else {
            224
        }
    }

    pub fn start_frame(&mut self) {
        self.in_vblank = false;
        self.sprite_overflow = 0;
        self.odd_field = !self.odd_field;
        self.drawn.settings_stale = true;
        if self.render {
            self.wide_lines = [false; MAX_LINES];
        }
    }

    /// Width of the finished frame. If some lines are hi-res, the others are stretched.
    pub fn settle_width(&mut self, height: usize) -> usize {
        if !self.wide_lines[..height].contains(&true) {
            return MAX_WIDTH / 2;
        }
        for (row, wide) in self.wide_lines[..height].iter_mut().enumerate() {
            if !std::mem::replace(wide, true) {
                self.drawn.forget(row);
                let line = &mut self.frame[row * MAX_WIDTH..][..MAX_WIDTH];
                for x in (0..MAX_WIDTH).rev() {
                    line[x] = line[x / 2];
                }
            }
        }
        MAX_WIDTH
    }

    pub fn enter_vblank(&mut self) {
        self.in_vblank = true;
        if !self.blank {
            self.oam_address = self.oam_reload << 1;
        }
    }

    /// Video memory is only reachable while the picture is off.
    pub fn vram_open(&self) -> bool {
        self.blank || self.in_vblank
    }

    pub fn latch_counters(&mut self, clock: i32) {
        self.h_counter = (clock / 4).clamp(0, 340) as u16;
        self.v_counter = self.line;
        self.counters_latched = true;
    }
}
