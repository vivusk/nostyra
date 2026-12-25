//! What can be said about a command of the RDP without drawing anything: which lines and
//! pixels it covers, how long it takes, and which parts of RAM it needs.

use std::ops::Range;

use crate::memory::{pieces, RAM};
use crate::rdp_modes::{Cycle, Modes};
use crate::rdp_pipeline::{Image, Pipeline, Scissor};
use crate::rdp_texture::{block_source, palette_source, tile_source, Source, Tile};

fn sign_extend(value: u64, bits: u32) -> i32 {
    ((value as u32) << (32 - bits)) as i32 >> (32 - bits)
}

/// The three edges of a triangle; a rectangle is one with upright edges. All x have 16 bits
/// of fraction and come with their step per line, all y are in quarters of a line.
pub struct Edges {
    top: i32,
    middle: i32,
    bottom: i32,
    /// The long edge is the left one.
    long_is_left: bool,
    long: (i32, i32),
    upper: (i32, i32),
    lower: (i32, i32),
}

/// One line of a shape: where each quarter of it begins and ends, in quarters of a pixel.
pub struct Line {
    pub y: i32,
    /// Where the long edge is, at the top of the line or at its last quarter.
    pub origin: i32,
    pub from: [i32; 4],
    pub to: [i32; 4],
}

impl Line {
    /// The pixels that are covered at least in part.
    #[inline(always)]
    pub fn pixels(&self) -> Range<i32> {
        let first = self.from.iter().fold(i32::MAX, |a, b| a.min(*b));
        let last = self.to.iter().fold(i32::MIN, |a, b| a.max(*b));
        if first < last {
            first >> 2..(last + 3) >> 2
        } else {
            0..0
        }
    }
}

impl Edges {
    pub fn of_triangle(words: &[u64]) -> Self {
        let y = |shift: u32| sign_extend(words[0] >> shift, 14);
        let edge = |word: u64| (sign_extend(word >> 32, 28), sign_extend(word, 30));
        Self {
            top: y(0),
            middle: y(16),
            bottom: y(32),
            long_is_left: words[0] >> 55 & 1 != 0,
            lower: edge(words[1]),
            long: edge(words[2]),
            upper: edge(words[3]),
        }
    }

    pub fn of_rectangle(word: u64) -> Self {
        let field = |shift: u32| (word >> shift & 0xFFF) as i32;
        let (left, right) = ((field(12) << 14, 0), (field(44) << 14, 0));
        Self {
            top: field(0),
            middle: field(32),
            bottom: field(32),
            long_is_left: true,
            long: left,
            upper: right,
            lower: right,
        }
    }

    /// The long edge moves away from the other ones. Then it is farthest out at the last
    /// quarter of a line, and the colours and so on count from there.
    pub fn is_late(&self) -> bool {
        (self.long.1 < 0) == self.long_is_left
    }

    /// Goes down the edges line by line. `see` gets every line from the top of the shape on,
    /// and whether it is drawn at all.
    #[inline(always)]
    pub fn walk(&self, scissor: &Scissor, mut see: impl FnMut(&Line, bool)) {
        let bottom = self.bottom.min(scissor.bottom);
        let top = self.top.max(scissor.top);
        // The lowest bit of an edge and of its steps is not wired up.
        let step = |(_, per_line): (i32, i32)| per_line >> 2 & !1;
        let steps = [self.long, self.upper, self.lower].map(step);
        let mut long = self.long.0 & !1;
        let mut short = self.upper.0 & !1;
        let origin = if self.is_late() {
            steps[0].wrapping_mul(3)
        } else {
            0
        };
        for y in self.top >> 2..=(bottom - 1) >> 2 {
            let mut line = Line {
                y,
                origin: long.wrapping_add(origin),
                from: [i32::MAX; 4],
                to: [i32::MIN; 4],
            };
            for quarter in 0..4 {
                let at = y * 4 + quarter as i32;
                if at == self.middle {
                    short = self.lower.0 & !1;
                }
                if at >= top && at < bottom {
                    let (left, right) = if self.long_is_left {
                        (long, short)
                    } else {
                        (short, long)
                    };
                    // The first quarter of a pixel at or behind the edge.
                    let round = |x: i32| x.saturating_add(0x3FFF) >> 14;
                    let from = round(left).max(scissor.left);
                    let to = round(right).min(scissor.right);
                    if from < to {
                        (line.from[quarter], line.to[quarter]) = (from, to);
                    }
                }
                long = long.wrapping_add(steps[0]);
                short = short.wrapping_add(steps[if at >= self.middle { 2 } else { 1 }]);
            }
            see(&line, y * 4 + 3 >= top && scissor.shows(y));
        }
    }
}

/// Pixels and lines of a rectangle that is filled or copied. Here the borders on the right
/// and at the bottom belong to it.
pub fn whole_pixels(word: u64, scissor: &Scissor) -> (Range<i32>, Range<i32>) {
    let field = |shift: u32| (word >> shift & 0xFFF) as i32 >> 2;
    (
        field(12).max(scissor.left >> 2)..(field(44) + 1).min((scissor.right >> 2) + 1),
        field(0).max(scissor.top >> 2)..(field(32) + 1).min((scissor.bottom + 3) >> 2),
    )
}

/// The time to get ready for a shape.
pub const TRIANGLE: u64 = 38;
pub const RECTANGLE: u64 = 16;

/// The time for some pixels of a line: the pipeline, or memory if that is slower.
pub fn time_to_draw(modes: &Modes, image: &Image, count: u64) -> u64 {
    let cycles = if modes.cycle == Cycle::Two { 2 } else { 1 };
    let colour = 1 + u64::from(modes.read_image);
    let depth = u64::from(modes.compare_depth) + u64::from(modes.write_depth);
    let bytes = (colour << image.size.saturating_sub(1)) + depth * 2;
    // About six bytes per cycle.
    4 + (count * cycles).max(count * bytes / 6)
}

pub fn time_to_fill(image: &Image, count: u64) -> u64 {
    4 + count / (8 >> image.size.saturating_sub(1))
}

pub fn time_to_copy(count: u64) -> u64 {
    4 + count / 4
}

/// Time for the commands that only wait or change a setting.
pub fn time_of_other(code: u32) -> u64 {
    match code {
        0x26 => 25,
        0x27 => 50,
        0x28 => 33,
        _ => 0,
    }
}

/// Bytes of RAM, from an address on. Behind the end it goes on at the beginning.
#[derive(Clone, Copy)]
pub struct Area {
    pub start: u32,
    pub length: u32,
}

impl Area {
    /// See [`pieces`].
    pub fn pieces(&self) -> impl Iterator<Item = Range<usize>> {
        pieces(self.start as usize % RAM, self.length as usize)
    }
}

/// What a command needs before it can be drawn somewhere else.
#[derive(Default)]
pub struct Needs {
    /// The time it takes, in cycles of the RCP.
    pub work: u64,
    /// It is the last one of a list.
    pub is_last: bool,
    /// A texture, or depth that is only compared.
    pub reads: Option<Area>,
    /// Parts of the picture and of the depth. They are read as well.
    pub draws: [Option<Area>; 2],
}

impl Needs {
    fn load(&mut self, source: Option<Source>) {
        if let Some(source) = source {
            self.work += source.work;
            self.reads = Some(source.area());
        }
    }
}

/// The settings that decide about time and place.
pub struct Outline {
    image: Image,
    depth_address: u32,
    texture_image: Image,
    scissor: Scissor,
    modes: Modes,
    is_yuv: [bool; 8],
}

impl Outline {
    pub fn new(pipeline: &Pipeline) -> Self {
        Self {
            image: pipeline.image,
            depth_address: pipeline.depth_address,
            texture_image: pipeline.texture_image,
            scissor: pipeline.scissor,
            modes: pipeline.modes,
            is_yuv: pipeline.textures.tiles.each_ref().map(Tile::is_yuv),
        }
    }

    /// Follows a command.
    pub fn command(&mut self, words: &[u64]) -> Needs {
        let word = words[0];
        let code = (word >> 56) as u32 & 0x3F;
        let mut needs = Needs {
            work: 1 + time_of_other(code),
            ..Needs::default()
        };
        let tile = (word >> 24 & 7) as usize;
        match code {
            0x08..=0x0F => {
                needs.work += TRIANGLE;
                self.shape(&Edges::of_triangle(words), &mut needs);
            }
            0x24 | 0x25 if self.modes.cycle == Cycle::Copy => {
                self.whole(word, false, &mut needs);
            }
            0x36 if self.modes.cycle == Cycle::Fill => self.whole(word, true, &mut needs),
            0x24 | 0x25 | 0x36 => {
                needs.work += RECTANGLE;
                self.shape(&Edges::of_rectangle(word), &mut needs);
            }
            0x29 => needs.is_last = true,
            0x2D => self.scissor = Scissor::from_command(word),
            0x2F => self.modes = Modes::new(word),
            0x30 => needs.load(Some(palette_source(word, &self.texture_image))),
            0x33 => needs.load(block_source(word, &self.texture_image, self.is_yuv[tile])),
            0x34 => needs.load(tile_source(word, &self.texture_image, self.is_yuv[tile])),
            0x35 => self.is_yuv[tile] = Tile::from_command(word).is_yuv(),
            0x3D => self.texture_image = Image::from_command(word),
            0x3E => self.depth_address = word as u32 & 0x00FF_FFFF,
            0x3F => self.image = Image::from_command(word),
            _ => {}
        }
        needs
    }

    fn shape(&self, edges: &Edges, needs: &mut Needs) {
        let is_flat = self.modes.is_flat();
        // Pixels by their number in the picture.
        let (mut first, mut end) = (i32::MAX, i32::MIN);
        edges.walk(&self.scissor, |line, is_drawn| {
            let pixels = line.pixels();
            if !is_drawn || pixels.is_empty() {
                return;
            }
            let count = (pixels.end - pixels.start) as u64;
            needs.work += if is_flat {
                time_to_fill(&self.image, count)
            } else {
                time_to_draw(&self.modes, &self.image, count)
            };
            let row = line.y * self.image.width as i32;
            first = first.min(row + pixels.start);
            end = end.max(row + pixels.end);
        });
        if first >= end {
            return;
        }
        needs.draws[0] = Some(self.colours(first, end, self.image.size.saturating_sub(1)));
        let depth = Area {
            start: self.depth_address.wrapping_add(first as u32 * 2),
            length: (end - first) as u32 * 2,
        };
        if !is_flat && self.modes.write_depth {
            needs.draws[1] = Some(depth);
        } else if !is_flat && self.modes.compare_depth {
            needs.reads = Some(depth);
        }
    }

    fn whole(&self, word: u64, is_fill: bool, needs: &mut Needs) {
        let (pixels, lines) = whole_pixels(word, &self.scissor);
        let count = (pixels.end - pixels.start).max(0) as u64;
        if lines.is_empty() {
            return;
        }
        if is_fill {
            if count > 0 {
                let lines = lines.clone().filter(|y| self.scissor.shows(*y)).count();
                needs.work += lines as u64 * time_to_fill(&self.image, count);
            }
        } else {
            needs.work += lines.len() as u64 * time_to_copy(count);
        }
        if count > 0 {
            let row = |y: i32| y * self.image.width as i32;
            let (first, end) = (
                row(lines.start) + pixels.start,
                row(lines.end - 1) + pixels.end,
            );
            needs.draws[0] = Some(if is_fill {
                self.colours(first, end, self.image.size.saturating_sub(1))
            } else {
                // Texels are copied as 8 or 16 bits.
                self.colours(first, end, u32::from(self.image.size != 1))
            });
        }
    }

    /// Pixels of the picture that take `1 << shift` bytes each.
    fn colours(&self, first: i32, end: i32, shift: u32) -> Area {
        // Pixels are counted from here, wherever the picture is said to begin.
        let start = self.image.address >> self.image.size.saturating_sub(1);
        Area {
            start: start.wrapping_add(first as u32) << shift,
            length: ((end - first) as u32) << shift,
        }
    }
}
