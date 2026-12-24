//! The interrupts of the picture chip: VBlank, and the signal behind the STAT interrupt.
//!
//! The signal is followed from one possible change to the next, and only if anyone waits
//! for it.

use crate::ppu::Ppu;
use crate::ppu_timing::{
    line_to_compare, FRAME, LINE, LINES, NEVER, ON_HBLANK, ON_LINE, ON_SEARCH, ON_VBLANK, SEARCH,
    SHORTEST_DRAW, STAT_IRQ, VBLANK_IRQ, VBLANK_LINE,
};

impl Ppu {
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
            if self.lyc >= LINES {
                return NEVER;
            }
            let lines = u64::from(LINES);
            let distance = |to: u8| (u64::from(to) + lines - u64::from(line)) % lines * LINE;
            let near = distance(self.lyc);
            if near > 0 && distance(line_after(self.lyc)) > 0 && self.lyc != 0 {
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
        if clock >= self.beam.next_change && !self.pause_begins(clock) {
            self.settle(clock);
            self.schedule(clock);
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
