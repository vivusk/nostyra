//! How the television is driven: when lines and fields come, and what shape its picture
//! has. The numbers are those of the television standards.

use crate::console::CLOCK;

/// A way to drive a television.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Timing {
    /// Cycles of the main processor for a line.
    pub line: u64,
    /// Half lines of a field; two fields that interlace have an odd number.
    half_lines: u64,
    /// Lines of a field with a picture in them.
    seen: u64,
    /// 50 fields a second instead of nearly 60.
    pub fifty: bool,
    /// What a full picture has: units of the display registers across, and lines.
    full: [u32; 2],
    wide: bool,
}

kept!(Timing {
    line,
    half_lines,
    seen,
    fifty,
    full,
    wide
});

const fn line(lines: u64, fields: [u64; 2]) -> u64 {
    CLOCK * fields[1] * 2 / (lines * fields[0])
}

const SIXTY: [u64; 2] = [60_000, 1001];
const FIFTY: [u64; 2] = [50, 1];

pub const NTSC: Timing = Timing {
    line: line(525, SIXTY),
    half_lines: 525,
    seen: 240,
    fifty: false,
    full: [2560, 448],
    wide: false,
};
const PAL: Timing = Timing {
    line: line(625, FIFTY),
    half_lines: 625,
    seen: 288,
    fifty: true,
    full: [2560, 512],
    wide: false,
};
const PROGRESSIVE_480: Timing = Timing {
    line: line(1050, SIXTY),
    half_lines: 1050,
    seen: 480,
    fifty: false,
    full: [1280, 480],
    wide: false,
};
const PROGRESSIVE_576: Timing = Timing {
    line: line(1250, FIFTY),
    half_lines: 1250,
    seen: 576,
    fifty: true,
    full: [1280, 576],
    wide: false,
};
const PROGRESSIVE_720: Timing = Timing {
    line: line(1500, SIXTY),
    half_lines: 1500,
    seen: 720,
    fifty: false,
    full: [1280, 720],
    wide: true,
};
const INTERLACED_1080: Timing = Timing {
    line: line(1125, SIXTY),
    half_lines: 1125,
    seen: 540,
    fifty: false,
    full: [1920, 1080],
    wide: true,
};

impl Timing {
    /// By the number that programs give the system. Those for monitors are not here.
    pub fn of_mode(mode: u32) -> Option<Self> {
        Some(match mode {
            2 => NTSC,
            3 => PAL,
            0x50 => PROGRESSIVE_480,
            0x51 => INTERLACED_1080,
            0x52 => PROGRESSIVE_720,
            0x53 => PROGRESSIVE_576,
            _ => return None,
        })
    }

    /// All that there are, for `state`.
    pub fn all() -> [Self; 6] {
        [
            NTSC,
            PAL,
            PROGRESSIVE_480,
            INTERLACED_1080,
            PROGRESSIVE_720,
            PROGRESSIVE_576,
        ]
    }

    /// Whether two fields can make a frame.
    pub fn interlaces(&self) -> bool {
        self.half_lines % 2 == 1
    }

    /// Cycles of a field.
    pub fn field(&self) -> u64 {
        self.line * self.half_lines / 2
    }

    /// Cycles of the part of a field that has a picture.
    pub fn seen(&self) -> u64 {
        self.line * self.seen
    }

    /// What a full picture has: units of the display registers, and lines.
    pub fn full(&self, interlaced: bool) -> [u32; 2] {
        let fields = if self.interlaces() && !interlaced {
            2
        } else {
            1
        };
        [self.full[0], self.full[1] / fields]
    }

    /// Width by height of the television.
    pub fn shape(&self) -> f32 {
        if self.wide {
            16.0 / 9.0
        } else {
            4.0 / 3.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_take_as_long_as_the_standards_say() {
        for (mode, rate) in [
            (2, 59.94),
            (3, 50.0),
            (0x50, 59.94),
            (0x51, 59.94),
            (0x52, 59.94),
            (0x53, 50.0),
        ] {
            let timing = Timing::of_mode(mode).unwrap();
            let own = CLOCK as f64 / timing.field() as f64;
            assert!((own / rate - 1.0).abs() < 2e-4, "{mode:X}: {own}");
            assert!(timing.seen() < timing.field());
        }
        assert_eq!(NTSC.line, 18_743);
        assert_eq!(Timing::of_mode(0x1A), None);
    }
}
