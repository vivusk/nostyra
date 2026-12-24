//! Address line 12, which the MMC3 and its relatives watch to count scanlines: it goes up
//! when the PPU turns from the left half of the pattern memory to the right one.

use crate::boards::Timer;
use crate::ppu::*;

/// Dots in a line at which the line goes up if only the sprites, or only the background,
/// come from the right half.
const SPRITES_RISE: i32 = 260;
const BACKGROUND_RISE: i32 = 324;
/// The first tile of all.
const FIRST_RISE: i32 = 4;
/// By then the MMC5 has seen the PPU read the same address three times: a new line.
const LINE_SEEN: i32 = 4;
/// Dots from one sprite's fetches to the next one's.
const SLOT: i32 = 8;
const NEVER: u8 = 0xFF;

pub struct Rises {
    /// What the board counts, if it is something here.
    pub watched: Timer,
    /// Rises before this dot are in `count`, which the console takes away.
    pos: i32,
    pub count: u32,
}

impl Default for Rises {
    fn default() -> Self {
        Self {
            watched: Timer::None,
            pos: 0,
            count: 0,
        }
    }
}

impl Rises {
    /// Forgets what was counted and starts at a dot.
    pub fn restart(&mut self, dot: i32) {
        (self.pos, self.count) = (dot, 0);
    }

    pub fn start_frame(&mut self) {
        self.pos = 0;
    }
}

/// The dots of a line at which the address line goes up.
struct LineRises {
    dots: [i32; 4],
    count: usize,
}

impl Ppu {
    /// Counts the rises before the dot `until`. The picture may lag behind.
    #[inline(always)]
    pub fn count_rises(&mut self, until: i32) {
        if matches!(self.rises.watched, Timer::Rises | Timer::Lines) {
            self.count_watched_rises(until);
        }
    }

    fn count_watched_rises(&mut self, until: i32) {
        let from = self.rises.pos;
        self.rises.pos = until.max(from);
        if !self.rendering() || until <= self.pre_render {
            return;
        }
        let mut start = from.max(self.pre_render) / LINE * LINE;
        while start < until {
            let line = self.line_rises(start);
            for dot in &line.dots[..line.count] {
                self.rises.count += u32::from((from..until).contains(&(start + dot)));
            }
            start += LINE;
        }
    }

    /// The dot after the rise that is the `number`th from now, if it is in this frame.
    pub fn time_of_rise(&mut self, number: u32) -> Option<i32> {
        if !self.rendering() {
            return None;
        }
        let from = self.rises.pos;
        let mut left = number;
        let mut start = from.max(self.pre_render) / LINE * LINE;
        while start < self.frame_dots {
            let line = self.line_rises(start);
            for dot in &line.dots[..line.count] {
                if start + dot >= from {
                    left -= 1;
                    if left == 0 {
                        return Some(start + dot + 1);
                    }
                }
            }
            start += LINE;
        }
        None
    }

    #[inline(always)]
    fn line_rises(&mut self, start: i32) -> LineRises {
        if self.rises.watched == Timer::Lines {
            return LineRises {
                dots: [LINE_SEEN; 4],
                count: usize::from(start > self.pre_render),
            };
        }
        if self.control & TALL_SPRITES != 0 {
            return self.tall_line_rises(start);
        }
        let background = self.control & BACKGROUND_TABLE != 0;
        let sprites = self.control & SPRITE_TABLE != 0;
        let dot = if sprites {
            SPRITES_RISE
        } else {
            BACKGROUND_RISE
        };
        let mut rises = LineRises {
            dots: [dot; 4],
            count: usize::from(background != sprites),
        };
        if background && start == self.pre_render {
            // The line was down during the whole vertical blank.
            rises.dots[0] = FIRST_RISE;
            rises.count += 1;
        }
        rises
    }

    /// Tall sprites come from either half, and empty places fetch tile 0xFF from the right
    /// one. The line has to be down for a while before it counts as going up again.
    fn tall_line_rises(&mut self, start: i32) -> LineRises {
        const DOWN: i32 = 10;
        let background = self.control & BACKGROUND_TABLE != 0;
        let next_line = (start - self.pre_render) / LINE;
        let mut numbers = [NEVER; 8];
        if next_line > 0 {
            let found = self.sprites_on(next_line as usize);
            numbers[..found.len()].copy_from_slice(found);
        }
        let mut rises = LineRises {
            dots: [0; 4],
            count: 0,
        };
        let mut add = |dot| {
            if rises.count < rises.dots.len() {
                rises.dots[rises.count] = dot;
                rises.count += 1;
            }
        };
        if background && start == self.pre_render {
            add(FIRST_RISE);
        }
        let mut down_since = if background { SPRITES_RISE - 4 } else { 0 };
        for (slot, &number) in numbers.iter().enumerate() {
            let right = number == NEVER || self.oam[usize::from(number) * 4 + 1] & 1 != 0;
            if right {
                let dot = SPRITES_RISE + slot as i32 * SLOT;
                if dot - down_since >= DOWN {
                    add(dot);
                }
                down_since = dot + 4;
            }
        }
        if background && BACKGROUND_RISE - down_since >= DOWN {
            add(BACKGROUND_RISE);
        }
        rises
    }

    /// Outside the picture the address lines show `v`.
    pub(crate) fn address_changed(&mut self, before: u16) {
        const LINE_12: u16 = 0x1000;
        let fetching = self.rendering() && self.pos >= self.pre_render;
        if self.rises.watched == Timer::Rises && !fetching && !before & self.v & LINE_12 != 0 {
            self.rises.count += 1;
        }
    }
}
