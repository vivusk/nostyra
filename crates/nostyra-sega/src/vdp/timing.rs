//! Where the beam is.

use super::*;

/// When within a line the status shows whether it is a visible one.
const VBLANK_CHANGE: i32 = 80;

impl Vdp {
    /// The horizontal counter, nine bits, at a time within the line.
    fn column(&self, time: i32) -> i32 {
        if self.h40() {
            // Pixels of eight clocks; during the sync pulse some take ten.
            let pixel = match time {
                ..=304 => time / 8,
                305..=604 => 38 + (time - 304) / 10,
                _ => 68 + (time - 604) / 8,
            };
            match 0x14A + pixel {
                column @ ..=0x16C => column,
                column => (column - 0x16D + 0x1C9) % 0x200,
            }
        } else {
            match 0x10A + time / 10 {
                column @ ..=0x127 => column,
                column => (column - 0x128 + 0x1D2) % 0x200,
            }
        }
    }

    /// When the horizontal blanking starts and ends.
    fn blanking(&self) -> (i32, i32) {
        if self.h40() {
            (224, 876)
        } else {
            (280, 860)
        }
    }

    fn line_number(&self, line: u16) -> u16 {
        let tall = self.height() == 240;
        let number = match (self.pal, tall) {
            (false, false) if line > 0xEA => line - 0xEB + 0x1E5,
            (true, false) if line > 0x102 => line - 0x103 + 0x1CA,
            (true, true) if line > 0x10A => line - 0x10B + 0x1D2,
            _ => line,
        };
        match self.registers[12] & 6 {
            // Interlaced: the ninth bit takes the place of the lowest.
            2 => number & 0xFE | number >> 8 & 1,
            6 => number << 1 & 0xFE | number >> 7 & 1,
            _ => number,
        }
    }

    pub(super) fn position_word(&self, now: i32) -> u16 {
        let (line, time) = self.position(now);
        (self.line_number(line) & 0xFF) << 8 | (self.column(time) >> 1) as u16
    }

    pub(super) fn in_vblank(&self, line: u16) -> bool {
        // The last line of the frame is already prepared like a visible one.
        let last = self.lines_per_frame() - 1;
        !self.enabled() || usize::from(line) >= self.height() && line != last
    }

    /// The status bits that depend on the time alone.
    pub(super) fn time_status(&self, now: i32) -> u16 {
        let (line, time) = self.position(now);
        let (start, end) = self.blanking();
        // This bit changes a little later than the line's number.
        let of_line = match line {
            _ if time >= VBLANK_CHANGE => line,
            0 => self.lines_per_frame() - 1,
            line => line - 1,
        };
        let mut status = if self.in_vblank(of_line) { VBLANK } else { 0 };
        if (start..end).contains(&time) {
            status |= HBLANK;
        }
        if now < self.dma_until {
            status |= DMA_BUSY;
        }
        if now >= self.fifo[3] {
            status |= FIFO_EMPTY;
        } else if now < self.fifo[0] {
            status |= FIFO_FULL;
        }
        status
    }

    /// Until when [`time_status`](Self::time_status) stays as it is.
    pub(super) fn status_stable_until(&self, now: i32) -> i32 {
        let (_, time) = self.position(now);
        let (start, end) = self.blanking();
        let mut until = match time {
            ..VBLANK_CHANGE => VBLANK_CHANGE,
            _ if time < start => start,
            _ if time < end => end,
            _ => LINE,
        } - time
            + now;
        // The frame interrupt also sets a bit.
        for event in [self.next_step, self.dma_until, self.fifo[0], self.fifo[3]] {
            if event > now {
                until = until.min(event);
            }
        }
        until
    }

    /// How long one access to video memory takes for data that waits.
    pub(super) fn slot(&self, now: i32) -> i32 {
        let (line, _) = self.position(now);
        LINE / self.slots(self.in_vblank(line))
    }

    /// Accesses per line that are free for data.
    pub(super) fn slots(&self, blank: bool) -> i32 {
        match (blank, self.h40()) {
            (true, true) => 205,
            (true, false) => 167,
            (false, true) => 18,
            (false, false) => 16,
        }
    }

    pub(super) fn time_in_line(&self, now: i32) -> (u16, i32) {
        self.position(now)
    }
}
