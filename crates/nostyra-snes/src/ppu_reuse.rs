//! Lines that come out the same as in the frame before are not drawn again.
//!
//! The output frame keeps its lines between frames. Next to each line stands what it was
//! drawn from: the settings by value, and which parts of the video memory, the palette and
//! the sprites it used. Changes to those carry the time they happened.

use crate::ppu::{Ppu, MAX_LINES, OBJ};

/// 16-bit words that hold all settings a line depends on.
const SETTINGS: usize = 48;
type Settings = [u16; SETTINGS];
/// The video memory is watched in blocks of 1 KiB, the palette in groups of 16 colours.
pub const BLOCK_SHIFT: u32 = 10;
const BLOCKS: usize = 64;

/// What the pixels of a line were read from, one bit per block or colour group.
#[derive(Clone, Copy, Default)]
pub struct Sources {
    pub blocks: u64,
    pub palettes: u16,
}

impl Sources {
    pub fn add(&mut self, others: Self) {
        self.blocks |= others.blocks;
        self.palettes |= others.palettes;
    }
}

#[derive(Clone)]
struct DrawnLine {
    /// When it was drawn; 0 if there is nothing to reuse.
    time: u64,
    settings: Settings,
    sources: Sources,
    wide: bool,
    /// The sprite overflow flags that drawing it raises.
    overflow: u8,
}

pub struct DrawnLines {
    /// Counts drawn lines.
    now: u64,
    lines: Vec<DrawnLine>,
    settings: Settings,
    /// A register was written since `settings` was put together.
    pub settings_stale: bool,
    block_changes: [u64; BLOCKS],
    newest_block: u64,
    palette_changes: [u64; 16],
    sprite_changes: [u64; 256],
}

impl Default for DrawnLines {
    fn default() -> Self {
        let nothing = DrawnLine {
            time: 0,
            settings: [0; SETTINGS],
            sources: Sources::default(),
            wide: false,
            overflow: 0,
        };
        Self {
            now: 1,
            lines: vec![nothing; MAX_LINES],
            settings: [0; SETTINGS],
            settings_stale: true,
            block_changes: [0; BLOCKS],
            newest_block: 0,
            palette_changes: [0; 16],
            sprite_changes: [0; 256],
        }
    }
}

impl DrawnLines {
    /// The next line to be drawn is the first one to see a change made now.
    pub fn next(&self) -> u64 {
        self.now + 1
    }

    #[inline(always)]
    pub fn block_changed(&mut self, address: usize) {
        self.newest_block = self.next();
        self.block_changes[address >> BLOCK_SHIFT & (BLOCKS - 1)] = self.newest_block;
    }

    pub fn color_changed(&mut self, index: usize) {
        // The backdrop is part of the settings. Gradients change it on every line.
        if index != 0 {
            self.palette_changes[index >> 4 & 15] = self.next();
        }
    }

    /// The sprites on `height` lines from `top` on (counted from 0) are others now.
    pub fn sprites_changed(&mut self, top: u8, height: u8) {
        let next = self.next();
        for row in 0..height {
            self.sprite_changes[usize::from(top.wrapping_add(row))] = next;
        }
    }

    pub fn all_sprites_changed(&mut self) {
        self.sprite_changes = [self.next(); 256];
    }

    /// The frame no longer holds what was drawn on `row`.
    pub fn forget(&mut self, row: usize) {
        self.lines[row].time = 0;
    }

    pub fn forget_all(&mut self) {
        self.settings_stale = true;
        self.newest_block = self.next();
        self.block_changes = [self.newest_block; BLOCKS];
        for line in &mut self.lines {
            line.time = 0;
        }
    }

    /// Whether the video memory `blocks` are the same since `time`.
    pub fn unchanged_since(&self, time: u64, mut blocks: u64) -> bool {
        if self.newest_block > time {
            while blocks != 0 {
                if self.block_changes[blocks.trailing_zeros() as usize] > time {
                    return false;
                }
                blocks &= blocks - 1;
            }
        }
        true
    }

    /// Whether the line on `row` is the one that would be drawn now.
    fn is_current(&self, row: usize, sprites: bool) -> bool {
        let line = &self.lines[row];
        if line.time == 0
            || line.settings != self.settings
            || sprites && self.sprite_changes[row] > line.time
            || !self.unchanged_since(line.time, line.sources.blocks)
        {
            return false;
        }
        let mut palettes = self.palette_changes.iter().enumerate();
        palettes
            .all(|(group, &change)| change <= line.time || line.sources.palettes >> group & 1 == 0)
    }
}

impl Ppu {
    /// Keeps the line on `row` from an earlier frame if drawing it would change nothing.
    /// `layers` are the ones that take part.
    pub fn reuse_line(&mut self, row: usize, layers: u8) -> bool {
        let sprites = layers >> OBJ & 1 != 0;
        if sprites {
            self.refresh_sprite_rows();
        }
        if std::mem::take(&mut self.drawn.settings_stale) {
            self.drawn.settings = self.line_settings();
        }
        self.drawn.settings[0] = self.palette[0];
        if !self.drawn.is_current(row, sprites) {
            return false;
        }
        let line = &self.drawn.lines[row];
        self.wide_lines[row] = line.wide;
        self.sprite_overflow |= line.overflow;
        true
    }

    /// Notes what the line just drawn on `row` was made from.
    pub fn remember_line(&mut self, row: usize, sources: Sources, overflow: u8) {
        self.drawn.now += 1;
        self.drawn.lines[row] = DrawnLine {
            time: self.drawn.now,
            settings: self.drawn.settings,
            sources,
            wide: self.wide_lines[row],
            overflow,
        };
    }

    /// Every register that changes how a line looks. Those that have no effect at the
    /// moment are left out, because some of them change all the time.
    fn line_settings(&self) -> Settings {
        let mut words = [0; SETTINGS];
        let pair = |high: u8, low: u8| u16::from(high) << 8 | u16::from(low);
        // Word 0 is the backdrop colour.
        words[1] = pair(self.brightness, self.mode);
        words[2] = pair(self.mosaic_size, u8::from(self.bg3_on_top));
        words[3] = pair(self.main_layers, self.sub_layers);
        words[4] = pair(self.main_windowed, self.sub_windowed);
        words[5] = pair(self.math_control, self.math_layers);
        words[6] = self.fixed_color;
        words[7] = pair(self.display_settings, self.obj_select);
        words[8] = pair(self.window_edges[0], self.window_edges[1]);
        words[9] = pair(self.window_edges[2], self.window_edges[3]);
        if self.oam_rotate {
            words[10] = 0x8000 | self.oam_reload;
        }
        if self.display_settings & 2 != 0 {
            words[11] = u16::from(self.odd_field);
        }
        for (word, rule) in words[12..18].iter_mut().zip(&self.windows) {
            *word = pair(rule.enable, rule.logic);
        }
        for (words, bg) in words[18..38]
            .as_chunks_mut::<5>()
            .0
            .iter_mut()
            .zip(&self.backgrounds)
        {
            let switches = u8::from(bg.big_tiles) | u8::from(bg.mosaic) << 1;
            *words = [
                bg.map_base,
                bg.tile_base,
                bg.h_scroll,
                bg.v_scroll,
                pair(bg.map_size, switches),
            ];
        }
        if self.mode == 7 {
            let m7 = &self.mode7;
            words[38..47].copy_from_slice(&[
                u16::from(m7.settings),
                m7.a as u16,
                m7.b as u16,
                m7.c as u16,
                m7.d as u16,
                m7.center_x,
                m7.center_y,
                m7.h_scroll,
                m7.v_scroll,
            ]);
        }
        words
    }
}
