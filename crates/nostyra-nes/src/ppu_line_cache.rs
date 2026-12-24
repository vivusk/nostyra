//! Background lines that stay decoded and coloured.
//!
//! Most of the picture is the same as in the last frame, or the same but scrolled. So each
//! line of each nametable is kept the way it looks, together with the time it was made;
//! everything it is made from carries the time of its last real change. Drawing a line is
//! then mostly copying.

use crate::palette::Palette;
use crate::ppu::PAGE;

const LINES: usize = 256;
/// Console nametables 0 to 3, then one place for whatever else is shown as nametable 0 to 3.
const PLACES: usize = 8;

#[derive(Clone)]
pub struct Line {
    /// Colour numbers: 0 is transparent, else palette * 4 + colour.
    pub index: [u8; 256],
    pub colors: [u32; 256],
    made: u64,
    colored: u64,
    nametable: u32,
    banks: [u32; 4],
    /// Bit n: palette n appears.
    palettes: u8,
}

/// A line of the picture without sprites: the two lines it consists of with the times they
/// got their colours, and the first column. Nothing needs to be done to draw it again.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Drawn {
    pub places: [usize; 2],
    pub colored: [u64; 2],
    pub start: usize,
    pub left_shown: bool,
}

pub struct LineCache {
    lines: Box<[Line]>,
    now: u64,
    /// Last change of each page of PPU memory, and of each row of tiles in the first four.
    pages: Box<[u64]>,
    rows: [[u64; 32]; 4],
    /// Last colour change that lines with a given set of palettes show.
    palettes: [u64; 16],
    rgb: Palette,
}

/// The bits of a byte, highest first, as eight bytes in memory order.
const SPREAD: [u64; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut bit = 0;
        while bit < 8 {
            table[byte] |= (byte as u64 >> (7 - bit) & 1) << (8 * bit);
            bit += 1;
        }
        byte += 1;
    }
    table
};

const ONES: u64 = 0x0101_0101_0101_0101;

/// Eight pixels from the two planes of a tile, plus the palette (0 to 3) where they are not
/// transparent.
#[inline(always)]
pub fn tile_pixels(low: u8, high: u8, palette: u8) -> u64 {
    let pixels = SPREAD[usize::from(low)] | SPREAD[usize::from(high)] << 1;
    let opaque = (pixels | pixels >> 1) & ONES;
    pixels | (opaque * (u64::from(palette) << 2))
}

impl LineCache {
    pub fn new(pages: usize, pal: bool) -> Self {
        let line = Line {
            index: [0; 256],
            colors: [0; 256],
            made: 0,
            colored: 0,
            nametable: 0,
            banks: [0; 4],
            palettes: 0,
        };
        Self {
            lines: vec![line; LINES * PLACES].into_boxed_slice(),
            now: 1,
            pages: vec![1; pages].into_boxed_slice(),
            rows: [[1; 32]; 4],
            palettes: [1; 16],
            rgb: Palette {
                pal,
                ..Palette::default()
            },
        }
    }

    /// After loading a state everything may be different.
    pub fn forget_all(&mut self, palette: &[u8; 32], mask: u8) {
        self.now += 1;
        self.pages.fill(self.now);
        self.rows = [[self.now; 32]; 4];
        self.rgb.update(palette, mask);
        self.palettes = [self.now; 16];
    }

    #[inline(always)]
    pub fn memory_changed(&mut self, offset: usize) {
        self.now += 1;
        let (page, inside) = (offset / PAGE, offset % PAGE);
        if let Some(rows) = self.rows.get_mut(page) {
            rows[inside / 32] = self.now;
            if inside >= 0x3C0 {
                // A line of attributes colours four rows of tiles.
                let first = (inside - 0x3C0) / 8 * 4;
                rows[first..first + 4].fill(self.now);
            }
        }
        if let Some(page) = self.pages.get_mut(page) {
            *page = self.now;
        }
    }

    pub fn page_changed(&mut self, page: usize) {
        self.now += 1;
        self.pages[page] = self.now;
    }

    /// Palette memory or the mask register changed.
    pub fn recolor(&mut self, palette: &[u8; 32], mask: u8) {
        self.now += 1;
        let changed = self.rgb.update(palette, mask);
        for (set, time) in self.palettes.iter_mut().enumerate() {
            // Bit 4: the backdrop, which shows through everywhere.
            if changed & (set | 0x10) != 0 {
                *time = self.now;
            }
        }
    }

    #[inline(always)]
    pub fn color(&self, entry: usize) -> u32 {
        self.rgb.colors[entry & 0x1F]
    }

    #[inline(always)]
    pub fn sprite_colors(&self) -> &[u32; 32] {
        &self.rgb.colors
    }

    #[inline(always)]
    pub fn colored(&self, place: usize) -> u64 {
        self.get(place).colored
    }

    #[inline(always)]
    pub fn get(&self, place: usize) -> &Line {
        &self.lines[place % (LINES * PLACES)]
    }

    /// Makes sure that the line `v` points at is up to date and returns its place. `banks`
    /// are the four pattern banks of the background, `v`'s column does not matter.
    #[inline(always)]
    pub fn prepare(
        &mut self,
        memory: &[u8],
        nametables: &[u32; 4],
        banks: [u32; 4],
        v: u16,
    ) -> usize {
        let number = usize::from(v >> 10 & 3);
        let nametable = nametables[number];
        let page = nametable as usize / PAGE;
        let row = usize::from(v >> 5 & 0x1F);
        let fine_y = usize::from(v >> 12 & 7);
        let (place, nametable_changed) = match self.rows.get(page) {
            Some(rows) => (page, rows[row]),
            None => (4 + number, self.page_time(page)),
        };
        let place = place * LINES + row * 8 + fine_y;
        let patterns_changed = banks.iter().fold(0, |time, &bank| {
            self.page_time(bank as usize / PAGE).max(time)
        });
        let line = &mut self.lines[place];
        if line.made < nametable_changed.max(patterns_changed)
            || line.banks != banks
            || line.nametable != nametable
        {
            line.decode(memory, nametable, banks, row, fine_y);
            // A time of its own: the same place can show two things within a frame.
            self.now += 1;
            line.made = self.now;
            line.colored = 0;
        }
        if line.colored < self.palettes[usize::from(line.palettes & 0xF)] {
            line.colored = self.now;
            for (color, &index) in line.colors.iter_mut().zip(&line.index) {
                *color = self.rgb.colors[usize::from(index & 0xF)];
            }
        }
        place
    }

    #[inline(always)]
    fn page_time(&self, page: usize) -> u64 {
        self.pages.get(page).copied().unwrap_or(0)
    }
}

impl Line {
    fn decode(
        &mut self,
        memory: &[u8],
        nametable: u32,
        banks: [u32; 4],
        row: usize,
        fine_y: usize,
    ) {
        (self.nametable, self.banks) = (nametable, banks);
        self.palettes = 0;
        let nametable = &memory[nametable as usize..][..PAGE];
        let tiles = &nametable[row * 32..][..32];
        let attributes = &nametable[0x3C0 + row / 4 * 8..][..8];
        let shift = (row & 2) << 1;
        for (column, (pixels, &tile)) in self
            .index
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip(tiles)
            .enumerate()
        {
            let palette = attributes[column / 4] >> (shift + (column & 2)) & 3;
            let bank = banks[usize::from(tile >> 6)] as usize;
            let at = bank + usize::from(tile & 0x3F) * 16 + fine_y;
            let (low, high) = match memory.get(at..at + 9) {
                Some(planes) => (planes[0], planes[8]),
                None => (0, 0),
            };
            if low | high != 0 {
                self.palettes |= 1 << palette;
            }
            pixels.copy_from_slice(&tile_pixels(low, high, palette).to_le_bytes());
        }
    }
}
