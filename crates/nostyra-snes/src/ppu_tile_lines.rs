//! Decoded lines of the tile backgrounds.
//!
//! A scrolling background shows the same tiles at another place. Its lines are kept as they
//! lie in the tilemap, so that scrolling only picks another part of them. A line is good
//! until its settings change or something it was decoded from does.

use crate::ppu::Ppu;
use crate::ppu_background::TileSettings;
use crate::ppu_reuse::Sources;

/// One line spans 64 tiles, which is as far as scrolling goes before the map repeats.
const LINE_WIDTH: usize = 512;
/// Neighbouring lines of a background never share a slot within one screen.
const LINES_PER_LAYER: usize = 256;

#[derive(Clone)]
struct TileLine {
    /// When it was last known to be good.
    time: u64,
    /// The settings and the line inside the background, 0 for none.
    key: u64,
    /// One bit for each decoded tile.
    decoded: u64,
    sources: Sources,
    pixels: [u16; LINE_WIDTH],
}

pub struct TileLines(Vec<TileLine>);

impl TileLines {
    pub fn new() -> Self {
        let nothing = TileLine {
            time: 0,
            key: 0,
            decoded: 0,
            sources: Sources::default(),
            pixels: [0; LINE_WIDTH],
        };
        Self(vec![nothing; 4 * LINES_PER_LAYER])
    }
}

impl Ppu {
    /// The pixels of background `layer` on its line `y` and the position of the leftmost
    /// visible one. Only for backgrounds of up to 512 pixels without a scroll per tile.
    pub fn tile_line<'a, const DEPTH: usize>(
        &self,
        lines: &'a mut TileLines,
        layer: usize,
        settings: &TileSettings,
        y: u16,
        sources: &mut Sources,
    ) -> (&'a [u16; LINE_WIDTH], usize) {
        let bg = &self.backgrounds[layer];
        let y = y & 0x3FF;
        let key = 1 << 63
            | u64::from(self.bg3_on_top) << 48
            | u64::from(self.mode) << 45
            | u64::from(bg.big_tiles) << 44
            | u64::from(bg.map_size) << 42
            | u64::from(y) << 32
            | u64::from(bg.tile_base) << 16
            | u64::from(bg.map_base);
        let line = &mut lines.0[layer * LINES_PER_LAYER + usize::from(y) % LINES_PER_LAYER];
        if line.key != key || !self.drawn.unchanged_since(line.time, line.sources.blocks) {
            line.key = key;
            line.decoded = 0;
            line.sources = Sources::default();
        }
        line.time = self.drawn.next();
        // 33 tiles, because the first and the last one can be cut off.
        let visible = 0x1_FFFF_FFFFu64.rotate_left(u32::from(bg.h_scroll >> 3 & 63));
        let mut missing = visible & !line.decoded;
        line.decoded |= visible;
        while missing != 0 {
            let column = missing.trailing_zeros() as usize;
            missing &= missing - 1;
            let x = (column * 8) as u16;
            let tile = self.tile_pixels::<DEPTH>(bg, settings, x, y, &mut line.sources);
            line.pixels[column * 8..][..8].copy_from_slice(&tile);
        }
        sources.add(line.sources);
        (&line.pixels, usize::from(bg.h_scroll) % LINE_WIDTH)
    }
}
