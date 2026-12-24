//! Lines that would look the same as in the last frame are not drawn again.

use crate::ppu::{Ppu, HEIGHT, SPRITES_ON};

/// All that a line is made from, by value or by the time of its last change.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct LineSettings {
    lcdc: u8,
    scy: u8,
    scx: u8,
    window_x: u8,
    /// The window's line, or 255 without a window.
    window_line: u8,
    left_wins: bool,
    sprites: u64,
    vram: u32,
    colors: u32,
}

pub struct DrawnLines {
    lines: [LineSettings; HEIGHT],
    /// Counters of changes. 0 means that a line has to be drawn whatever happens.
    vram: u32,
    colors: u32,
}

impl Default for DrawnLines {
    fn default() -> Self {
        Self {
            lines: [LineSettings::default(); HEIGHT],
            vram: 1,
            colors: 1,
        }
    }
}

impl DrawnLines {
    #[inline]
    pub fn vram_changed(&mut self) {
        self.vram = self.vram.wrapping_add(1).max(1);
    }

    pub fn colors_changed(&mut self) {
        self.colors = self.colors.wrapping_add(1).max(1);
    }

    pub fn forget_all(&mut self) {
        self.lines.fill(LineSettings::default());
    }

    pub fn forget(&mut self, line: usize) {
        self.lines[line] = LineSettings::default();
    }

    /// Notes what a line is about to be drawn with; false if it already looks like that.
    pub fn needs(&mut self, line: usize, settings: LineSettings) -> bool {
        let changed = self.lines[line] != settings;
        self.lines[line] = settings;
        changed
    }
}

impl Ppu {
    pub fn line_settings(&mut self, line: usize, has_window: bool) -> LineSettings {
        let has_sprites = self.lcdc & SPRITES_ON != 0;
        if has_sprites {
            self.refresh_sprites();
        }
        LineSettings {
            lcdc: self.lcdc,
            scy: self.scy,
            scx: self.scx,
            window_x: if has_window { self.window_x } else { 0 },
            window_line: if has_window { self.window_line } else { 255 },
            left_wins: self.left_wins,
            sprites: if has_sprites {
                self.sprites.prints[line]
            } else {
                0
            },
            vram: self.drawn.vram,
            colors: self.drawn.colors,
        }
    }
}
