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

pub struct Rises {
    /// What the board counts, if it is something here.
    pub watched: Timer,
    /// Rises before this dot are in `count`, which the console takes away.
    pos: i32,
    pub count: u32,
    /// All rises so far, and the last answer of `time_of_rise` with the number it was for.
    total: u32,
    planned: Option<(u32, Option<i32>)>,
}

impl Default for Rises {
    fn default() -> Self {
        Self {
            watched: Timer::None,
            pos: 0,
            count: 0,
            total: 0,
            planned: None,
        }
    }
}

impl Rises {
    /// Forgets what was counted and starts at a dot.
    pub fn restart(&mut self, dot: i32) {
        (self.pos, self.count) = (dot, 0);
        self.planned = None;
    }

    /// What decides when the line goes up is not the same any more.
    #[inline(always)]
    pub fn plan_again(&mut self) {
        self.planned = None;
    }

    #[inline(always)]
    fn add(&mut self, rises: u32) {
        self.count += rises;
        self.total = self.total.wrapping_add(rises);
    }

    pub fn start_frame(&mut self) {
        self.pos = 0;
        self.planned = None;
    }
}

/// The dots of a line at which the address line goes up.
#[derive(Clone, Copy)]
struct LineRises {
    dots: [i16; 6],
    count: u8,
}

impl LineRises {
    const NONE: Self = Self {
        dots: [0; 6],
        count: 0,
    };

    const fn add(&mut self, dot: i32) {
        self.dots[self.count as usize] = dot as i16;
        self.count += 1;
    }

    fn one(dot: i32) -> Self {
        let mut rises = Self::NONE;
        rises.add(dot);
        rises
    }

    fn iter(&self) -> impl Iterator<Item = i32> + '_ {
        self.dots[..usize::from(self.count)]
            .iter()
            .map(|&dot| i32::from(dot))
    }
}

/// Lines with tall sprites, which come from either half: by whether the background comes
/// from the right one, and by a bit for each of the eight places that says so of its sprite.
static TALL_LINES: [[LineRises; 256]; 2] = {
    let mut lines = [[LineRises::NONE; 256]; 2];
    let mut places = 0;
    while places < 256 {
        lines[0][places] = tall_line(places, false);
        lines[1][places] = tall_line(places, true);
        places += 1;
    }
    lines
};

/// The line has to be down for a while before it counts as going up again.
const fn tall_line(places: usize, background: bool) -> LineRises {
    const DOWN: i32 = 10;
    let mut rises = LineRises::NONE;
    let mut down_since = if background { SPRITES_RISE - 4 } else { 0 };
    let mut place = 0;
    while place < 8 {
        if places >> place & 1 != 0 {
            let dot = SPRITES_RISE + place * SLOT;
            if dot - down_since >= DOWN {
                rises.add(dot);
            }
            down_since = dot + 4;
        }
        place += 1;
    }
    if background && BACKGROUND_RISE - down_since >= DOWN {
        rises.add(BACKGROUND_RISE);
    }
    rises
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
            for dot in line.iter() {
                self.rises
                    .add(u32::from((from..until).contains(&(start + dot))));
            }
            start += LINE;
        }
    }

    /// The dot after the rise that is the `number`th from now, if it is in this frame.
    pub fn time_of_rise(&mut self, number: u32) -> Option<i32> {
        let wanted = self.rises.total.wrapping_add(number);
        match self.rises.planned {
            Some((planned, dot)) if planned == wanted => dot,
            _ => {
                let dot = self.find_rise(number);
                self.rises.planned = Some((wanted, dot));
                dot
            }
        }
    }

    fn find_rise(&mut self, number: u32) -> Option<i32> {
        if !self.rendering() {
            return None;
        }
        let from = self.rises.pos;
        let mut left = number;
        let mut start = from.max(self.pre_render) / LINE * LINE;
        while start < self.frame_dots {
            let line = self.line_rises(start);
            for dot in line.iter() {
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
        let background = self.control & BACKGROUND_TABLE != 0;
        let sprites = self.control & SPRITE_TABLE != 0;
        let rises = if self.rises.watched == Timer::Lines {
            return if start > self.pre_render {
                LineRises::one(LINE_SEEN)
            } else {
                LineRises::NONE
            };
        } else if self.control & TALL_SPRITES != 0 {
            let next_line = (start - self.pre_render) / LINE;
            TALL_LINES[usize::from(background)][usize::from(self.right_sprites(next_line as usize))]
        } else {
            match (background, sprites) {
                (false, true) => LineRises::one(SPRITES_RISE),
                (true, false) => LineRises::one(BACKGROUND_RISE),
                _ => LineRises::NONE,
            }
        };
        if background && start == self.pre_render {
            // The line was down during the whole vertical blank.
            let mut all = LineRises::one(FIRST_RISE);
            rises.iter().for_each(|dot| all.add(dot));
            return all;
        }
        rises
    }

    /// Outside the picture the address lines show `v`.
    pub(crate) fn address_changed(&mut self, before: u16) {
        const LINE_12: u16 = 0x1000;
        let fetching = self.rendering() && self.pos >= self.pre_render;
        if self.rises.watched == Timer::Rises && !fetching && !before & self.v & LINE_12 != 0 {
            self.rises.add(1);
        }
    }
}
