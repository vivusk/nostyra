//! Where the beam is, and what follows from it: LY, STAT, interrupts, locked memory.
//!
//! A line takes 456 clocks: looking for sprites (mode 2), drawing (mode 3), and a pause
//! (mode 0) that is shorter the longer drawing took. None of it is stepped through; the
//! position follows from the time.

use nostyra_core_kit::state_fields;

use crate::ppu::{Ppu, SPRITES_ON, WINDOW_ON};
use crate::ppu_line::NO_WINDOW;

pub const LINE: u64 = 456;
pub const LINES: u8 = 154;
pub const FRAME: u64 = LINE * LINES as u64;
const VBLANK_LINE: u8 = 144;
pub const NEVER: u64 = u64::MAX;

/// Clocks into the line at which the search for sprites, then drawing begin.
const SEARCH: u64 = 4;
pub const DRAW: u64 = 84;
/// Video memory is taken a little before that.
const LOCKED: u64 = 80;
/// Drawing takes at least this long.
const SHORTEST_DRAW: u64 = 172;
/// The window makes it this much longer.
pub const WINDOW_DELAY: u64 = 6;
/// Copies start this long after the end of drawing.
const COPY_DELAY: u64 = 1;
/// LY already shows 0 during most of the last line.
const EARLY_ZERO: u64 = 4;

pub const VBLANK_IRQ: u8 = 1;
pub const STAT_IRQ: u8 = 2;

const ON_HBLANK: u8 = 0x08;
const ON_VBLANK: u8 = 0x10;
const ON_SEARCH: u8 = 0x20;
const ON_LINE: u8 = 0x40;

pub struct Beam {
    pub line: u8,
    /// Time the line began. The chip has to be on.
    pub start: u64,
    /// The first line after switching on does not look for sprites.
    pub first: bool,
    /// End of drawing on this line without the window, once settings that still change can
    /// no longer move it.
    pub fixed_end: u16,
    /// The window began on this line; its settings changed last at this point of the line.
    pub window_began: bool,
    pub changed: u16,
    /// The sources of the STAT interrupt together form one signal; an interrupt comes when
    /// it rises. This is its level at the time `seen`.
    pub level: bool,
    pub seen: u64,
    pub next_vblank: u64,
    /// Interrupts that came up and were not collected yet.
    pub raised: u8,
    /// The chip was switched off while LY and LYC were equal.
    pub equal: bool,
    /// The program saw the VBlank interrupt before the event for it could run.
    pub announced: bool,
    /// Not part of the state: time of the next possible change of the signal, and whether
    /// anyone waits for it.
    pub next_change: u64,
    pub watched: bool,
}

state_fields!(Beam: line, start, first, fixed_end, window_began, changed, level, seen, next_vblank, raised, equal);

impl Default for Beam {
    fn default() -> Self {
        Self {
            line: 0,
            start: 0,
            first: false,
            fixed_end: 0,
            window_began: false,
            changed: 0,
            level: false,
            seen: 0,
            next_vblank: NEVER,
            raised: 0,
            equal: false,
            announced: false,
            next_change: NEVER,
            watched: false,
        }
    }
}

impl Ppu {
    /// Moves the beam to `clock` and returns how far into the line that is.
    #[inline]
    pub fn advance(&mut self, clock: u64) -> u64 {
        let mut dot = clock.wrapping_sub(self.beam.start);
        while dot >= LINE && dot < 1 << 40 {
            self.next_beam_line();
            dot -= LINE;
        }
        dot
    }

    fn next_beam_line(&mut self) {
        self.beam.start += LINE;
        self.beam.first = false;
        self.forget_line();
        if self.beam.line + 1 == LINES {
            self.complete_lines(VBLANK_LINE);
            self.restart_picture();
            self.warming_up = false;
            self.beam.line = 0;
        } else {
            self.beam.line += 1;
        }
    }

    fn forget_line(&mut self) {
        self.beam.fixed_end = 0;
        self.beam.window_began = false;
        self.beam.changed = 0;
    }

    pub fn restart_picture(&mut self) {
        (self.next_line, self.next_x) = (0, 0);
        (self.window_line, self.window_x) = (0, NO_WINDOW);
        (self.window_seen, self.window_reached) = (false, false);
    }

    pub fn switch_on(&mut self, clock: u64) {
        self.beam.line = 0;
        self.beam.start = clock - SEARCH;
        self.beam.first = true;
        self.forget_line();
        self.beam.seen = clock;
        self.beam.next_vblank = self.beam.start + u64::from(VBLANK_LINE) * LINE;
        // The interrupt follows closely.
        self.beam.next_vblank += if self.color { 4 } else { 2 };
        self.refresh_level(clock);
    }

    pub fn switch_off(&mut self, clock: u64) {
        let dot = self.advance(clock);
        self.beam.equal = line_to_compare(self.beam.line, dot) == Some(self.lyc);
        self.beam.line = 0;
        self.beam.first = false;
        self.beam.next_vblank = NEVER;
        self.beam.seen = clock;
        // The comparison keeps its result, and with it the interrupt signal.
        self.beam.level = self.beam.equal && self.stat & ON_LINE != 0;
    }

    /// End of drawing on a line, in clocks from its start.
    pub fn draw_end(&mut self, line: u8) -> u64 {
        let current = line == self.beam.line;
        let mut end = if current && self.beam.fixed_end != 0 {
            u64::from(self.beam.fixed_end)
        } else {
            self.shortest_end(line)
        };
        if self.window_begins(line) {
            end += WINDOW_DELAY;
        }
        end
    }

    /// The end without a window.
    fn shortest_end(&mut self, line: u8) -> u64 {
        let mut end = DRAW - 2 + SHORTEST_DRAW + u64::from(self.scx & 7);
        if self.lcdc & SPRITES_ON != 0 {
            end += self.sprite_delay(line);
        }
        // The first line after switching on is a little out of step.
        if self.beam.first && line == self.beam.line {
            end += 2;
        }
        end
    }

    /// Does the window begin on this line, as far as one can tell now?
    fn window_begins(&self, line: u8) -> bool {
        let current = line == self.beam.line;
        if current && self.beam.window_began {
            return true;
        }
        self.lcdc & WINDOW_ON != 0
            && self.wx <= 166
            && (self.window_reached || (self.next_line..=line).contains(&self.wy))
            && (!current || self.window_dot() >= u64::from(self.beam.changed))
    }

    /// When the beam gets to the window's left edge.
    fn window_dot(&self) -> u64 {
        DRAW + 3 + u64::from(self.scx & 7) + u64::from(self.wx)
    }

    /// Before a register changes: what the rest of the line depends on was read already.
    fn fix_draw_end(&mut self, dot: u64) {
        if dot < DRAW || self.beam.line >= VBLANK_LINE {
            return;
        }
        if self.beam.fixed_end == 0 {
            self.beam.fixed_end = self.shortest_end(self.beam.line) as u16;
        }
        if self.window_dot() < dot {
            self.beam.window_began = self.window_begins(self.beam.line);
        }
        self.beam.changed = dot as u16;
    }

    /// At double speed, programs see the end of drawing a little later.
    fn read_lag(&self) -> u64 {
        2 * u64::from(self.fast)
    }

    fn mode(&mut self, dot: u64) -> u8 {
        if self.beam.line >= VBLANK_LINE {
            return if self.beam.line == VBLANK_LINE && dot < SEARCH {
                0
            } else {
                1
            };
        }
        match dot {
            0..SEARCH => 0,
            SEARCH..DRAW if self.beam.first => 0,
            SEARCH..DRAW => 2,
            _ if dot < self.draw_end(self.beam.line) + self.read_lag() => 3,
            _ => 0,
        }
    }

    pub fn read_ly(&mut self, clock: u64) -> u8 {
        if !self.is_on() {
            return 0;
        }
        let dot = self.advance(clock);
        if self.beam.line == LINES - 1 && dot >= EARLY_ZERO {
            0
        } else {
            self.beam.line
        }
    }

    pub fn read_stat(&mut self, clock: u64) -> u8 {
        if !self.is_on() {
            return 0x80 | self.stat | u8::from(self.beam.equal) << 2;
        }
        let dot = self.advance(clock);
        let equal = line_to_compare(self.beam.line, dot) == Some(self.lyc);
        0x80 | self.stat | u8::from(equal) << 2 | self.mode(dot)
    }

    /// When LY or STAT will next read differently.
    pub fn next_status_change(&mut self, clock: u64) -> u64 {
        if !self.is_on() {
            return NEVER;
        }
        let dot = self.advance(clock);
        let end = if self.beam.line < VBLANK_LINE {
            self.draw_end(self.beam.line) + self.read_lag()
        } else {
            LINE
        };
        let next = [SEARCH, 8, 12, DRAW, end, LINE]
            .into_iter()
            .find(|&at| at > dot)
            .unwrap_or(LINE);
        self.beam.start + next
    }

    #[inline]
    pub fn is_video_memory_free(&mut self, clock: u64) -> bool {
        if !self.is_on() {
            return true;
        }
        let dot = self.advance(clock);
        self.beam.line >= VBLANK_LINE || dot < self.lock() || dot >= self.draw_end(self.beam.line)
    }

    fn lock(&self) -> u64 {
        if self.beam.first {
            DRAW
        } else {
            LOCKED
        }
    }

    /// Colours are only looked up while pixels leave.
    pub fn are_palettes_free(&mut self, clock: u64) -> bool {
        if !self.is_on() {
            return true;
        }
        let dot = self.advance(clock);
        self.beam.line >= VBLANK_LINE || dot < DRAW || dot >= self.draw_end(self.beam.line) + 3
    }

    /// Writes still get through for a moment when reads no longer do.
    #[inline]
    pub fn is_video_memory_writable(&mut self, clock: u64) -> bool {
        if !self.is_on() {
            return true;
        }
        let dot = self.advance(clock);
        self.beam.line >= VBLANK_LINE || dot < DRAW || dot >= self.draw_end(self.beam.line)
    }

    pub fn is_oam_free(&mut self, clock: u64) -> bool {
        if !self.is_on() {
            return true;
        }
        let dot = self.advance(clock);
        self.beam.line >= VBLANK_LINE
            || dot >= self.draw_end(self.beam.line)
            || self.beam.first && dot < DRAW
    }

    pub fn is_oam_writable(&mut self, clock: u64) -> bool {
        // Before the search and between it and drawing nobody uses the sprite memory.
        self.is_oam_free(clock)
            || !self.color && {
                let dot = self.advance(clock);
                dot < SEARCH || (LOCKED..DRAW).contains(&dot)
            }
    }

    /// Time the next pause between lines begins, for copies that wait for it.
    pub fn next_hblank(&mut self, clock: u64) -> u64 {
        if !self.is_on() {
            return NEVER;
        }
        let dot = self.advance(clock);
        let line = self.beam.line;
        if line < VBLANK_LINE {
            let end = self.draw_end(line);
            if dot < end {
                return self.beam.start + end + COPY_DELAY;
            }
        }
        let (skip, next) = if line + 1 < VBLANK_LINE {
            (1, line + 1)
        } else {
            (LINES - line, 0)
        };
        self.beam.start + u64::from(skip) * LINE + self.draw_end(next) + COPY_DELAY
    }

    /// The same, but not the pause that `clock` may be in.
    pub fn hblank_after(&mut self, clock: u64) -> u64 {
        if self.is_on() && self.is_hblank(clock) {
            let next_line = self.beam.start + LINE;
            // Only looks ahead: the beam itself must not leave the present.
            if self.beam.line + 1 < VBLANK_LINE {
                return next_line + self.draw_end(self.beam.line + 1) + COPY_DELAY;
            }
            let first = u64::from(LINES - self.beam.line) * LINE;
            return self.beam.start + first + self.draw_end(0);
        }
        self.next_hblank(clock)
    }

    pub fn is_hblank(&mut self, clock: u64) -> bool {
        let dot = self.advance(clock);
        self.beam.line < VBLANK_LINE && dot >= self.draw_end(self.beam.line)
    }

    /// Level of the interrupt signal at a point of a line.
    fn level_at(&mut self, line: u8, dot: u64) -> bool {
        let visible = line < VBLANK_LINE;
        (self.stat & ON_LINE != 0 && line_to_compare(line, dot) == Some(self.lyc))
            || (self.stat & ON_VBLANK != 0 && !visible && (line > VBLANK_LINE || dot >= SEARCH))
            || (self.stat & ON_SEARCH != 0 && self.search_begins(line, dot))
            || (self.stat & ON_HBLANK != 0 && visible && dot >= self.draw_end(line))
    }

    /// The search for sprites reports its beginning only. Line 144 begins as if there were
    /// one, and the first line after switching on has none.
    fn search_begins(&self, line: u8, dot: u64) -> bool {
        let first = self.beam.first && line == self.beam.line;
        match line {
            0 => !first && (SEARCH..2 * SEARCH).contains(&dot),
            1..=VBLANK_LINE => dot < SEARCH,
            _ => false,
        }
    }

    /// The next point after (`line`, `dot`) at which the signal may change, counted from the
    /// start of `line`.
    fn next_change_after(&mut self, line: u8, dot: u64) -> u64 {
        if self.stat & !ON_LINE == 0 {
            // Only one line matters: skip ahead to it.
            let end = line_after(self.lyc);
            if self.lyc >= LINES {
                return NEVER;
            }
            let distance = |to: u8| u64::from((to + LINES - line) % LINES) * LINE;
            let near = distance(self.lyc);
            if near > 0 && distance(end) > 0 && self.lyc != 0 {
                return near;
            }
        }
        let visible = line < VBLANK_LINE;
        if self.stat == ON_HBLANK && !(visible && dot < self.draw_end(line)) {
            // The signal falls with the line; only where it rises again matters.
            return if line + 1 < VBLANK_LINE {
                LINE + self.draw_end(line + 1)
            } else {
                u64::from(LINES - line) * LINE
            };
        }
        let has = |source: u8| self.stat & source != 0;
        let on_line = has(ON_LINE) && (line == self.lyc || line == LINES - 1);
        let begins = on_line
            || has(ON_VBLANK) && line == VBLANK_LINE
            || has(ON_SEARCH) && line <= VBLANK_LINE;
        if dot < SEARCH && begins {
            return SEARCH;
        }
        let on_last = on_line && line == LINES - 1;
        if dot < 8 && (on_last || has(ON_SEARCH) && line == 0) {
            return 8;
        }
        if dot < 12 && on_last {
            return 12;
        }
        if visible && has(ON_HBLANK) {
            let end = self.draw_end(line);
            if end > dot {
                return end;
            }
        }
        LINE
    }

    /// Follows the interrupt signal up to `clock`.
    pub fn settle(&mut self, clock: u64) {
        if !self.is_on() {
            return;
        }
        if clock >= self.beam.next_change || !self.beam.watched {
            self.follow_level(clock);
        }
        let dot = self.advance(clock);
        if self.stat == ON_HBLANK {
            self.beam.level = self.level_at(self.beam.line, dot);
        }
        self.fix_draw_end(dot);
        self.beam.seen = clock;
    }

    fn follow_level(&mut self, clock: u64) {
        if self.stat == 0 {
            self.beam.level = false;
            return;
        }
        // The beam may be ahead of what was followed so far.
        let (mut line, mut start) = (self.beam.line, self.beam.start);
        while start > self.beam.seen {
            line = if line == 0 { LINES - 1 } else { line - 1 };
            start -= LINE;
        }
        while self.beam.seen >= start + LINE {
            line = line_after(line);
            start += LINE;
        }
        let mut dot = self.beam.seen - start;
        loop {
            let next = self.next_change_after(line, dot);
            if next == NEVER || start + next > clock {
                return;
            }
            dot = next;
            while dot >= LINE {
                line = line_after(line);
                start += LINE;
                dot -= LINE;
            }
            let level = self.level_at(line, dot);
            // With the pauses alone the falls in between are left out.
            if level && (!self.beam.level || self.stat == ON_HBLANK) {
                self.beam.raised |= STAT_IRQ;
            }
            self.beam.level = level;
        }
    }

    /// The signal after a register changed at `clock`.
    pub fn refresh_level(&mut self, clock: u64) {
        if !self.is_on() {
            return;
        }
        let dot = self.advance(clock);
        let level = self.level_at(self.beam.line, dot);
        if level && !self.beam.level {
            self.beam.raised |= STAT_IRQ;
        }
        self.beam.level = level;
    }

    /// Works out when the signal can change next, if anyone cares.
    pub fn schedule(&mut self, clock: u64) {
        self.beam.next_change = NEVER;
        if !self.is_on() {
            return;
        }
        self.refresh_level(clock);
        self.beam.seen = clock;
        if self.beam.watched && self.stat != 0 {
            let dot = self.advance(clock);
            let next = self.next_change_after(self.beam.line, dot);
            if next != NEVER {
                self.beam.next_change = self.beam.start + next;
            }
        }
    }

    pub fn next_event(&self) -> u64 {
        self.beam.next_vblank.min(self.beam.next_change)
    }

    /// Raises the VBlank interrupt if it is time, also in the middle of an instruction.
    pub fn announce_vblank(&mut self, clock: u64) {
        if clock >= self.beam.next_vblank && !self.beam.announced {
            self.beam.announced = true;
            self.beam.raised |= VBLANK_IRQ;
        }
    }

    /// `settle` and `schedule` for the most frequent case by far: only the pauses between
    /// lines matter, and one has just begun. False if it is not that simple.
    fn pause_begins(&mut self, clock: u64) -> bool {
        let due = self.beam.next_change;
        // The program may have seen the interrupt already, by reading the flags.
        if self.stat != ON_HBLANK || self.beam.seen >= due || clock >= due + SHORTEST_DRAW {
            return false;
        }
        let dot = self.advance(clock);
        let line = self.beam.line;
        if line >= VBLANK_LINE || dot < self.draw_end(line) {
            return false;
        }
        self.beam.raised |= STAT_IRQ;
        self.beam.level = true;
        self.beam.seen = clock;
        self.fix_draw_end(dot);
        self.beam.next_change = self.beam.start + self.next_change_after(line, dot);
        true
    }

    /// Runs what is due at `clock`. True if the picture is complete.
    pub fn run_events(&mut self, clock: u64) -> bool {
        if clock >= self.beam.next_change {
            if !self.pause_begins(clock) {
                self.settle(clock);
                self.schedule(clock);
            }
        }
        if clock < self.beam.next_vblank {
            return false;
        }
        self.announce_vblank(clock);
        self.beam.announced = false;
        self.beam.next_vblank += FRAME;
        self.advance(clock);
        self.complete_lines(VBLANK_LINE);
        true
    }
}

fn line_after(line: u8) -> u8 {
    if line + 1 >= LINES {
        0
    } else {
        line + 1
    }
}

/// The line number LYC is compared with. Around a change of LY there is none.
fn line_to_compare(line: u8, dot: u64) -> Option<u8> {
    match (line, dot) {
        (0, _) => Some(0),
        (_, 0..SEARCH) => None,
        (153, 4..8) => Some(153),
        (153, 8..12) => None,
        (153, _) => Some(0),
        _ => Some(line),
    }
}
