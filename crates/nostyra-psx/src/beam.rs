//! Where the picture beam is.
//!
//! The video chip has a clock of its own. Its ratio to the processor's clock is kept as a
//! fraction, so that no error adds up and every platform counts alike.

use nostyra_core_kit::state_fields;

/// The processor's clock, in Hz.
pub const CLOCK_RATE: u64 = 33_868_800;

/// How the two television systems divide time.
struct Standard {
    /// Video clocks per line.
    line: u64,
    /// One processor cycle is `video / processor` video clocks.
    video: u64,
    processor: u64,
    /// Lines of a picture without interlace.
    lines: u32,
    /// Lines of the two half pictures with interlace.
    half_pictures: [u32; 2],
}

const NTSC: Standard = Standard {
    line: 3413,
    video: 715_909,
    processor: 451_584,
    lines: 263,
    half_pictures: [263, 262],
};
const PAL: Standard = Standard {
    line: 3406,
    video: 709_379,
    processor: 451_584,
    lines: 314,
    half_pictures: [313, 312],
};

/// Pictures per second.
pub fn frame_rate(pal: bool, interlaced: bool) -> f64 {
    let standard = if pal { &PAL } else { &NTSC };
    let lines = if interlaced {
        f64::from(standard.half_pictures[0] + standard.half_pictures[1]) / 2.0
    } else {
        standard.lines.into()
    };
    CLOCK_RATE as f64 * standard.video as f64
        / (standard.processor as f64 * standard.line as f64 * lines)
}

pub struct Beam {
    /// When line `anchor_line` started: a clock, and what is left over in units of
    /// `1 / video` cycles.
    anchor: u64,
    remainder: u32,
    anchor_line: u32,
    /// Lines from power-on to the anchor.
    lines_before: u64,
    pub pal: bool,
    pub interlaced: bool,
    /// Which half picture is drawn, with interlace.
    pub odd: bool,
    /// The visible part: in video clocks from the start of a line, and in lines.
    pub horizontal: [u32; 2],
    pub vertical: [u32; 2],
    /// Video clocks per pixel.
    pub divider: u32,
}
state_fields!(Beam: anchor, remainder, anchor_line, lines_before, pal, interlaced, odd,
    horizontal, vertical, divider);

impl Beam {
    pub fn new(pal: bool) -> Self {
        Self {
            anchor: 0,
            remainder: 0,
            anchor_line: 0,
            lines_before: 0,
            pal,
            interlaced: false,
            odd: false,
            horizontal: [0x200, 0x200 + 2560],
            vertical: [0x10, 0x100],
            divider: 10,
        }
    }

    fn standard(&self) -> &'static Standard {
        if self.pal {
            &PAL
        } else {
            &NTSC
        }
    }

    /// Lines of the current picture.
    pub fn lines(&self) -> u32 {
        let standard = self.standard();
        if self.interlaced {
            standard.half_pictures[usize::from(self.odd)]
        } else {
            standard.lines
        }
    }

    /// Video clocks since the anchor.
    fn video_clocks(&self, now: u64) -> u64 {
        let standard = self.standard();
        // Time since the anchor, in `1 / video` cycles; damaged states may be far off.
        let since = now.saturating_sub(self.anchor).min(1 << 32);
        (since * standard.video).saturating_sub(self.remainder.into()) / standard.processor
    }

    /// Lines since the anchor, and video clocks into the line.
    fn split(&self, now: u64) -> (u64, u32) {
        let clocks = self.video_clocks(now);
        let line = self.standard().line;
        (clocks / line, (clocks % line) as u32)
    }

    /// The line and the video clocks into it.
    pub fn position(&self, now: u64) -> (u32, u32) {
        let (lines, clocks) = self.split(now);
        (self.anchor_line + lines as u32, clocks)
    }

    /// The first cycle at which the beam is that many video clocks behind the anchor.
    fn time_of(&self, clocks: u64) -> u64 {
        let standard = self.standard();
        self.anchor
            + (clocks * standard.processor + u64::from(self.remainder)).div_ceil(standard.video)
    }

    /// When a line of this picture starts.
    pub fn line_start(&self, line: u32) -> u64 {
        self.time_of(u64::from(line.saturating_sub(self.anchor_line)) * self.standard().line)
    }

    /// Moves the anchor to the start of the current line. The line keeps its number, or
    /// becomes the first one of the next picture.
    pub fn move_anchor(&mut self, now: u64) {
        let standard = self.standard();
        let (lines, _) = self.split(now);
        let units = lines * standard.line * standard.processor + u64::from(self.remainder);
        self.anchor += units / standard.video;
        self.remainder = (units % standard.video) as u32;
        self.anchor_line += lines as u32;
        self.lines_before += lines;
        if self.anchor_line >= self.lines() {
            self.anchor_line = 0;
            if self.interlaced {
                self.odd = !self.odd;
            }
        }
    }

    /// Changes between the television systems, at the start of the current line.
    pub fn set_standard(&mut self, pal: bool, now: u64) {
        self.move_anchor(now);
        if self.pal != pal {
            self.pal = pal;
            self.remainder = 0;
        }
    }

    pub fn in_vertical_blank(&self, line: u32) -> bool {
        !(self.vertical[0]..self.vertical[1]).contains(&line)
    }

    pub fn in_horizontal_blank(&self, now: u64) -> bool {
        let (_, clocks) = self.split(now);
        !(self.horizontal[0]..self.horizontal[1]).contains(&clocks)
    }

    fn blank_start(&self) -> u32 {
        self.horizontal[1].min(self.standard().line as u32 - 1)
    }

    /// Horizontal blanks since power-on.
    pub fn blanks(&self, now: u64) -> u64 {
        let (lines, clocks) = self.split(now);
        self.lines_before + lines + u64::from(clocks >= self.blank_start())
    }

    /// When the blank with this number starts.
    pub fn time_of_blank(&self, number: u64) -> u64 {
        let line = number.saturating_sub(self.lines_before + 1).min(1 << 20);
        self.time_of(line * self.standard().line + u64::from(self.blank_start()))
    }

    /// When the current horizontal blank ends or the next one starts.
    pub fn next_blank_edge(&self, now: u64) -> u64 {
        let (lines, clocks) = self.split(now);
        let start = lines * self.standard().line;
        let [visible, blank] = [
            self.horizontal[0].min(self.blank_start()),
            self.blank_start(),
        ];
        let edge = if clocks < visible {
            start + u64::from(visible)
        } else if clocks < blank {
            start + u64::from(blank)
        } else {
            start + self.standard().line + u64::from(visible)
        };
        self.time_of(edge).max(now + 1)
    }

    /// Pixels per line, as the timers count them.
    fn dots_per_line(&self) -> u64 {
        let line = self.standard().line as u32;
        // 425.75 is the only one that is rounded up.
        u64::from(
            if line % self.divider * 4 >= 3 * self.divider && self.divider == 8 {
                line / self.divider + 1
            } else {
                line / self.divider
            },
        )
    }

    /// Pixels since power-on.
    pub fn dots(&self, now: u64) -> u64 {
        let (lines, clocks) = self.split(now);
        let dots = self.dots_per_line();
        (self.lines_before + lines) * dots + u64::from(clocks / self.divider).min(dots)
    }

    /// When the pixel with this number is over.
    pub fn time_of_dot(&self, number: u64) -> u64 {
        let dots = self.dots_per_line();
        let since = number.saturating_sub(self.lines_before * dots).min(1 << 28);
        self.time_of(since / dots * self.standard().line + since % dots * u64::from(self.divider))
    }

    /// Brings values of a damaged state back into reach.
    /// No picture may have started before `earliest`.
    pub fn repair(&mut self, earliest: u64, now: u64) {
        self.anchor = self.anchor.clamp(earliest, now);
        self.remainder %= self.standard().video as u32;
        // Beyond the last line, too, after a change of the video mode.
        self.anchor_line = self.anchor_line.min(0x3FF);
        if self.lines_before > 1 << 48 {
            // Not at the limit, or the next line would be beyond it again.
            self.lines_before = 0;
        }
        if !matches!(self.divider, 4 | 5 | 7 | 8 | 10) {
            self.divider = 10;
        }
        for edge in self.horizontal.iter_mut().chain(&mut self.vertical) {
            *edge &= 0xFFF;
        }
    }
}
