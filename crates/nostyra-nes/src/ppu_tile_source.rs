//! Boards that do more than switch pattern banks: they watch or answer every single fetch.

use crate::banks::{EXTRA_RAM_PAGE, FIRST_CHR_PAGE};
use crate::ppu::{Ppu, BACKGROUND_TABLE, PAGE};

/// Where background tiles come from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Plain,
    /// MMC2 and MMC4: fetching tile 0xFD or 0xFE switches the half it was fetched from.
    Latched {
        /// Page of each half after 0xFD and after 0xFE.
        pages: [[u32; 2]; 2],
        /// In the left half only the first line of the tile counts (MMC2).
        first_line_only: bool,
    },
    /// MMC5 with a bank and a palette for every tile, or a split screen.
    Mmc5 {
        extended: bool,
        /// Upper bits of the banks in extended mode.
        bank_high: u8,
        split: Option<Split>,
        chr_pages: u32,
    },
}

/// The MMC5's vertical split: columns that come from its own RAM.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Split {
    pub right_side: bool,
    pub first_column: u8,
    pub scroll: u8,
    /// Bank of 4 KiB.
    pub bank: u8,
}

#[derive(Clone, Copy, Default)]
pub struct Tile {
    pub low: u8,
    pub high: u8,
    pub palette: u8,
}

impl Source {
    pub fn latched(&self) -> bool {
        matches!(self, Self::Latched { .. })
    }
}

impl Ppu {
    /// Fetches the background tile at `v` for `line` of the picture. `column` counts the
    /// tiles of the line, the partly visible first one being 0.
    pub(crate) fn fetch_tile(&mut self, v: u16, column: i32, line: i32) -> Tile {
        let nametable = self.nametables[usize::from(v >> 10 & 3)] as usize;
        let at = usize::from(v & 0x3FF);
        let tile = self.byte(nametable + at);
        let attribute = 0x3C0 | at >> 4 & 0x38 | at >> 2 & 7;
        let palette = self.byte(nametable + attribute) >> (at >> 4 & 4 | at & 2) & 3;
        let table = u16::from(self.control & BACKGROUND_TABLE) << 8;
        let pattern = table | u16::from(tile) << 4 | v >> 12;
        let mut place = self.offset(pattern);
        let mut palette = palette;
        if let Source::Mmc5 {
            extended,
            bank_high,
            split,
            chr_pages,
        } = self.source
        {
            let extra = EXTRA_RAM_PAGE as usize * PAGE;
            let bank_start =
                |bank: u32| (FIRST_CHR_PAGE + bank * 4 % chr_pages.max(1)) as usize * PAGE;
            let inside = |split: &Split| {
                let right = column >= i32::from(split.first_column);
                // The line before the picture has none.
                right == split.right_side && column < 32 && line >= 0
            };
            if let Some(split) = split.filter(inside) {
                let y = (usize::from(split.scroll) + line as usize) % 240;
                let at = y / 8 * 32 + column as usize;
                let tile = usize::from(self.byte(extra + at));
                let attribute = 0x3C0 | at >> 4 & 0x38 | at >> 2 & 7;
                palette = self.byte(extra + attribute) >> (at >> 4 & 4 | at & 2) & 3;
                place = bank_start(split.bank.into()) + tile * 16 + y % 8;
            } else if extended {
                let entry = self.byte(extra + at);
                let bank = u32::from(bank_high) << 6 | u32::from(entry & 0x3F);
                palette = entry >> 6;
                place = bank_start(bank) + usize::from(pattern & 0xFFF);
            }
        }
        let fetched = Tile {
            low: self.byte(place),
            high: self.byte(place + 8),
            palette,
        };
        self.watch_fetch(pattern);
        fetched
    }

    /// Whether the whole line at `v` comes from the banks that are shown now: it has no tile
    /// that switches to the other ones.
    #[inline(always)]
    pub(crate) fn same_banks_all_along(&self, v: u16) -> bool {
        let Source::Latched {
            first_line_only, ..
        } = self.source
        else {
            return false;
        };
        let half = usize::from(self.control & BACKGROUND_TABLE != 0);
        if half == 0 && first_line_only && v >> 12 != 0 {
            return true;
        }
        let switch = if self.latches[half] == 0 { 0xFE } else { 0xFD };
        let row = usize::from(v & 0x3E0);
        [v, v ^ 0x400].iter().all(|v| {
            let start = self.nametables[usize::from(v >> 10 & 3)] as usize + row;
            let tiles = self.memory.get(start..start + 32).unwrap_or(&[]);
            !tiles
                .iter()
                .fold(false, |found, &tile| found | (tile == switch))
        })
    }

    /// The upper half of a tile was fetched from here.
    #[inline(always)]
    pub(crate) fn watch_fetch(&mut self, pattern: u16) {
        if self.source.latched() {
            self.switch_latch(pattern);
        }
    }

    fn switch_latch(&mut self, pattern: u16) {
        let Source::Latched {
            first_line_only, ..
        } = self.source
        else {
            return;
        };
        let latch = match pattern & 0x0FF0 {
            0x0FD0 => 0,
            0x0FE0 => 1,
            _ => return,
        };
        let half = usize::from(pattern >> 12 & 1);
        if half == 0 && first_line_only && pattern & 7 != 0 {
            return;
        }
        if self.latches[half] != latch {
            self.latches[half] = latch;
            self.show_latched_banks();
        }
    }

    pub(crate) fn show_latched_banks(&mut self) {
        if let Source::Latched { pages, .. } = self.source {
            for bank in 0..8 {
                let half = bank / 4;
                let page = pages[half][usize::from(self.latches[half] & 1)] + bank as u32 % 4;
                self.chr[bank] = page * PAGE as u32;
                self.sprite_chr[bank] = self.chr[bank];
            }
        }
    }
}
