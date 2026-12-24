//! The two scrolling planes and the window, which takes the place of the first one.

use super::pixels::*;
use super::*;

/// Room to the left of the line for a column that is partly visible.
const MARGIN: usize = 16;
type Row = [u8; WIDTH + 2 * MARGIN];

/// Everything but the video memory that the background of a line depends on.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Background {
    enabled: bool,
    wide: bool,
    double_lines: bool,
    odd_field: bool,
    /// Places of plane A, window and plane B.
    tables: [u8; 3],
    size: u8,
    window: [u8; 2],
    scroll_x: [u16; 2],
    scroll_y: [u16; 2],
    /// Set while each column has its own vertical scrolling: counts its changes.
    columns: Option<u32>,
    /// Where the scrolling values came from.
    page: u32,
}

/// One plane on one line.
struct Plane {
    table: u32,
    scroll_x: u16,
    /// 0 for plane A, 1 for B.
    number: usize,
    /// A column that shows the tiles of the one after it.
    wrong_column: usize,
}

impl Vdp {
    pub(super) fn background_of_line(&self, line: usize) -> Background {
        let mode = self.registers[11];
        let row = line as u32
            & match mode & 3 {
                0 => 0,
                1 => 7,
                2 => !7,
                _ => !0,
            };
        let scroll = u32::from(self.registers[13] & 0x3F) << 10 | row << 2;
        let columns = mode & 4 != 0;
        Background {
            enabled: self.enabled(),
            wide: self.h40(),
            double_lines: self.double_lines(),
            odd_field: self.odd_field && self.double_lines(),
            tables: [self.registers[2], self.registers[3], self.registers[4]],
            size: self.registers[16],
            window: [self.registers[17], self.registers[18]],
            scroll_x: [self.vram_word(scroll), self.vram_word(scroll | 2)].map(|x| x & 0x3FF),
            scroll_y: if columns {
                [0; 2]
            } else {
                [self.vsram[0], self.vsram[1]]
            },
            columns: columns.then_some(self.vsram_changes),
            page: scroll >> 10,
        }
    }

    /// Returns the KiB of video memory that were used.
    pub(super) fn draw_background(
        &self,
        line: usize,
        background: &Background,
        out: &mut [u8; WIDTH],
    ) -> u64 {
        if !background.enabled {
            return 0;
        }
        let mut pages = 0;
        let mut row: Row = [0; WIDTH + 2 * MARGIN];
        let width = self.width();
        let plane_b = Plane {
            table: u32::from(self.registers[4] & 7) << 13,
            scroll_x: background.scroll_x[1],
            number: 1,
            wrong_column: usize::MAX,
        };
        let window = self.window_range(line);
        let plane_a = Plane {
            table: u32::from(self.registers[2] & 0x38) << 10,
            scroll_x: background.scroll_x[0],
            number: 0,
            // The chip has no time to fetch the column that the window's right edge cuts.
            wrong_column: if window.start == 0 && !window.is_empty() {
                window.end / 16
            } else {
                usize::MAX
            },
        };
        self.draw_plane(line, &plane_b, &mut row, &mut pages);
        if window.is_empty() {
            self.draw_plane(line, &plane_a, &mut row, &mut pages);
        } else if window.len() == width {
            self.draw_window(line, window, &mut row, &mut pages);
        } else {
            let mut both: Row = [0; WIDTH + 2 * MARGIN];
            self.draw_plane(line, &plane_a, &mut both, &mut pages);
            both[MARGIN + window.start..MARGIN + window.end].fill(0);
            self.draw_window(line, window, &mut both, &mut pages);
            let over = both.as_chunks().0.iter();
            for (under, over) in row.as_chunks_mut().0.iter_mut().zip(over) {
                let merged = merge(u64::from_le_bytes(*over), u64::from_le_bytes(*under));
                *under = merged.to_le_bytes();
            }
        }
        out[..width].copy_from_slice(&row[MARGIN..MARGIN + width]);
        pages
    }

    /// The part of the line that the window covers.
    fn window_range(&self, line: usize) -> std::ops::Range<usize> {
        let width = self.width();
        let [across, down] = [self.registers[17], self.registers[18]];
        let edge = usize::from(down & 0x1F) * 8;
        if (line >= edge) == (down & 0x80 != 0) {
            return 0..width;
        }
        let edge = (usize::from(across & 0x1F) * 16).min(width);
        if across & 0x80 != 0 {
            edge..width
        } else {
            0..edge
        }
    }

    /// Draws one tile's row over what is there.
    #[inline]
    fn draw_tile(&self, name: u16, line: u32, at: usize, row: &mut Row, pages: &mut u64) {
        let (number, rows) = if self.double_lines() {
            (u32::from(name & 0x3FF) << 6, 15)
        } else {
            (u32::from(name & 0x7FF) << 5, 7)
        };
        let line = if name & 0x1000 != 0 { !line } else { line } & rows;
        let address = number | line << 2;
        *pages |= 1 << (address >> 10 & 63);
        let pattern = self.vram[address as usize >> 2 & 0x3FFF];
        let raised = (name >> 15) as u8 * RAISED;
        let under = load(row, at);
        if pattern == 0 {
            if raised != 0 {
                save(row, at, under | all(raised));
            }
            return;
        }
        let pixels = spread(pattern, name & 0x800 != 0);
        let look = ((name >> 13 & 3) as u8 * 0x10) | ((name >> 15) as u8 * FRONT);
        let pixels = (pixels | all(look)) & opaque(pixels) | all(raised);
        save(row, at, merge(pixels, under));
    }

    fn draw_plane(&self, line: usize, plane: &Plane, row: &mut Row, pages: &mut u64) {
        let size = self.registers[16];
        let (width_mask, pitch) = match size & 3 {
            1 => (63, 64),
            3 => (127, 128),
            _ => (31, 32),
        };
        // The bits of the height go into the row's number as they are. A plane has no more
        // than 8 KiB, so wide ones do not have all of them. Width 2 is not a real one: only the first row shows.
        let height_mask = (u32::from(size) << 1 & 0x60 | 0x1F)
            & match size & 3 {
                0 => 0x7F,
                1 => 0x3F,
                2 => 0,
                _ => 0x1F,
            };
        let shift = u32::from(self.double_lines());
        let line = (line as u32) << shift | u32::from(self.odd_field) & shift;
        let columns = self.registers[11] & 4 != 0;
        let fine = usize::from(plane.scroll_x & 15);
        let count = self.width() / 16;
        // Tile at the left edge of the column that may be cut off.
        let first = (0_u32
            .wrapping_sub(u32::from(plane.scroll_x >> 4))
            .wrapping_sub(1))
            * 2;
        for column in 0..=count {
            if column == 0 && fine == 0 {
                continue;
            }
            let shown = column + usize::from(column == plane.wrong_column && fine != 0);
            let scroll = match (columns, shown) {
                (false, _) => self.vsram[plane.number],
                // The cut off column has no entry of its own.
                (true, 0) if self.h40() => self.vsram[38] & self.vsram[39],
                (true, 0) => 0,
                (true, column) => self.vsram[(column - 1) * 2 + plane.number],
            };
            let y = line + u32::from(scroll);
            let tile_line = y >> shift >> 3 & height_mask;
            let table = plane.table + tile_line * pitch * 2;
            for half in 0..2 {
                let tile = (first.wrapping_add(shown as u32 * 2) + half) & width_mask;
                let address = table + tile * 2;
                *pages |= 1 << (address >> 10 & 63);
                let name = self.vram_word(address);
                let at = column * 16 + fine + half as usize * 8;
                self.draw_tile(name, y, at, row, pages);
            }
        }
    }

    fn draw_window(
        &self,
        line: usize,
        range: std::ops::Range<usize>,
        row: &mut Row,
        pages: &mut u64,
    ) {
        let (table, pitch) = if self.h40() {
            (u32::from(self.registers[3] & 0x3C) << 10, 64)
        } else {
            (u32::from(self.registers[3] & 0x3E) << 10, 32)
        };
        let table = table + (line as u32 >> 3) * pitch * 2;
        let shift = u32::from(self.double_lines());
        let line = (line as u32) << shift | u32::from(self.odd_field) & shift;
        for at in range.step_by(8) {
            let address = table + at as u32 / 4;
            *pages |= 1 << (address >> 10 & 63);
            self.draw_tile(self.vram_word(address), line, MARGIN + at, row, pages);
        }
    }
}
