//! Letters for the programs of the console, drawn from the outlines of Noto Sans. What comes
//! out goes into the memory of programs, so it has to be the same everywhere: everything here
//! is done with whole numbers. The tables are read as the TrueType specification has them.

use std::sync::OnceLock;

const FILE: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf");

/// Parts of a dot in the outlines.
const PART: i32 = 256;
/// Lines that are looked at for each row of dots.
const LINES: i32 = 8;
/// Pieces that a curve is cut into.
const PIECES: i32 = 8;
/// How dark a dot is at most.
pub const DARKEST: u32 = 15;
/// Letters that are made of others may be made of others again, but not for ever.
const DEPTH: u32 = 4;
/// Dots around a letter that its shadow is larger.
const BLUR: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// Dots from line to line, in 64ths.
    pub size: i32,
    pub is_bold: bool,
    pub is_slanted: bool,
}

/// Where a letter reaches, from where it stands, in 64ths of a dot. Up is positive.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub left: i32,
    pub right: i32,
    pub bottom: i32,
    pub top: i32,
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Letter {
    pub bounds: Bounds,
    /// How far it is to the next one, in 64ths of a dot.
    pub advance: i32,
    /// The left column and the top row of the image, in dots.
    pub left: i32,
    pub top: i32,
    pub wide: usize,
    pub high: usize,
}

/// An image, row by row, with values up to [`DARKEST`].
pub struct Image {
    pub wide: usize,
    pub dots: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
struct Point {
    x: i32,
    y: i32,
    is_on: bool,
}

type Outline = Vec<Vec<Point>>;

/// Where the tables are in the file.
struct Face {
    glyphs: usize,
    places: usize,
    widths: usize,
    width_count: usize,
    letters: usize,
    units: i32,
}

// Reading beyond the end gives 0.

fn byte(at: usize) -> usize {
    FILE.get(at).copied().unwrap_or(0).into()
}

fn short(at: usize) -> usize {
    byte(at) << 8 | byte(at + 1)
}

fn signed(at: usize) -> i32 {
    (short(at) as u16 as i16).into()
}

fn long(at: usize) -> usize {
    short(at) << 16 | short(at + 2)
}

fn face() -> &'static Face {
    static FACE: OnceLock<Face> = OnceLock::new();
    FACE.get_or_init(|| {
        let table = |name: &[u8; 4]| {
            let mut entries = (0..short(4)).map(|i| 12 + 16 * i);
            let entry = entries.find(|&at| long(at) == u32::from_be_bytes(*name) as usize);
            entry.map_or(FILE.len(), |at| long(at + 8))
        };
        let map = table(b"cmap");
        let mut maps = (0..short(map + 2)).map(|i| map + 4 + 8 * i);
        let unicode = maps.find(|&at| long(at) == 0x0003_0001);
        Face {
            glyphs: table(b"glyf"),
            places: table(b"loca"),
            widths: table(b"hmtx"),
            width_count: short(table(b"hhea") + 34).max(1),
            letters: unicode.map_or(FILE.len(), |at| map + long(at + 4)),
            units: (short(table(b"head") + 18) as i32).max(1),
        }
    })
}

impl Face {
    /// The number of the glyph for a letter. 0 if there is none.
    fn glyph(&self, code: u16) -> usize {
        let (map, code) = (self.letters, usize::from(code));
        let count = short(map + 6) / 2;
        let ends = map + 14;
        let Some(i) = (0..count).find(|i| short(ends + 2 * i) >= code) else {
            return 0;
        };
        let starts = ends + 2 * count + 2;
        let start = short(starts + 2 * i);
        if start > code {
            return 0;
        }
        let delta = short(starts + 2 * (count + i));
        let place = starts + 2 * (2 * count + i);
        let offset = short(place);
        let glyph = match offset {
            0 => code,
            _ => short(place + offset + 2 * (code - start)),
        };
        if glyph == 0 {
            0
        } else {
            (glyph + delta) & 0xFFFF
        }
    }

    fn width(&self, glyph: usize) -> i32 {
        short(self.widths + 4 * glyph.min(self.width_count - 1)) as i32
    }

    /// The outline of a glyph in the units of the file.
    fn outline(&self, glyph: usize, depth: u32) -> Outline {
        let [at, end] = [glyph, glyph + 1].map(|i| self.glyphs + long(self.places + 4 * i));
        if end <= at {
            return Vec::new();
        }
        let count = signed(at);
        if count >= 0 {
            simple(at + 10, count as usize)
        } else if depth > 0 {
            self.compound(at + 10, depth)
        } else {
            Vec::new()
        }
    }

    fn compound(&self, mut at: usize, depth: u32) -> Outline {
        let mut outline = Vec::new();
        loop {
            let (flags, glyph) = (short(at), short(at + 2));
            at += 4;
            let [x, y] = if flags & 1 != 0 {
                at += 4;
                [signed(at - 4), signed(at - 2)]
            } else {
                at += 2;
                [at - 2, at - 1].map(|at| i32::from(byte(at) as u8 as i8))
            };
            // Shares of 0x4000.
            let mut scale = [0x4000, 0, 0, 0x4000];
            let (places, step): (&[usize], usize) = match flags & 0xC8 {
                0 => (&[], 0),
                8 => (&[0, 3], 2),
                0x40 => (&[0, 3], 4),
                _ => (&[0, 1, 2, 3], 8),
            };
            for (i, &place) in places.iter().enumerate() {
                scale[place] = signed(at + if step == 2 { 0 } else { 2 * i });
            }
            at += step;
            for mut line in self.outline(glyph, depth - 1) {
                for point in &mut line {
                    let [a, b, c, d] = scale;
                    let old = *point;
                    point.x = ((old.x * a + old.y * c + 0x2000) >> 14) + x;
                    point.y = ((old.x * b + old.y * d + 0x2000) >> 14) + y;
                }
                outline.push(line);
            }
            if flags & 0x20 == 0 {
                return outline;
            }
        }
    }
}

fn simple(at: usize, count: usize) -> Outline {
    let ends: Vec<usize> = (0..count).map(|i| short(at + 2 * i) + 1).collect();
    let points = ends.last().copied().unwrap_or(0);
    let mut at = at + 2 * count;
    at += 2 + short(at);
    let mut flags = Vec::with_capacity(points);
    while flags.len() < points {
        let flag = byte(at);
        at += 1;
        let mut times = 1;
        if flag & 8 != 0 {
            times += byte(at);
            at += 1;
        }
        flags.resize(flags.len() + times, flag);
    }
    let mut read = |is_short: usize, is_same: usize| -> Vec<i32> {
        let mut value = 0;
        let values = flags[..points].iter().map(|flag| {
            if flag & is_short != 0 {
                let step = byte(at) as i32;
                at += 1;
                value += if flag & is_same != 0 { step } else { -step };
            } else if flag & is_same == 0 {
                value += signed(at);
                at += 2;
            }
            value
        });
        values.collect()
    };
    let (x, y) = (read(2, 0x10), read(4, 0x20));
    let mut outline = Vec::with_capacity(count);
    let mut from = 0;
    for end in ends {
        let line = (from..end).map(|i| Point {
            x: x[i],
            y: y[i],
            is_on: flags[i] & 1 != 0,
        });
        outline.push(line.collect());
        from = end;
    }
    outline
}

/// Divides and rounds, always in the same direction.
fn divide(value: i64, by: i64) -> i32 {
    (2 * value + by).div_euclid(2 * by) as i32
}

/// A closed line without curves.
fn straighten(line: &[Point]) -> Vec<[i32; 2]> {
    let middle = |a: Point, b: Point| Point {
        x: (a.x + b.x).div_euclid(2),
        y: (a.y + b.y).div_euclid(2),
        is_on: true,
    };
    let (Some(&first), Some(&last)) = (line.first(), line.last()) else {
        return Vec::new();
    };
    let begin = match (first.is_on, last.is_on) {
        (true, _) => first,
        (false, true) => last,
        _ => middle(first, last),
    };
    let mut points = vec![[begin.x, begin.y]];
    let (mut from, mut over) = (begin, None::<Point>);
    for &point in line.iter().chain([&begin]) {
        let to = match (over, point.is_on) {
            (None, true) => {
                points.push([point.x, point.y]);
                from = point;
                continue;
            }
            (None, false) => {
                over = Some(point);
                continue;
            }
            (Some(_), true) => point,
            (Some(over), false) => middle(over, point),
        };
        if let Some(over) = over {
            for i in 1..=PIECES {
                let left = PIECES - i;
                let at = |from: i32, over: i32, to: i32| {
                    let sum = from * left * left + 2 * over * left * i + to * i * i;
                    divide(sum.into(), (PIECES * PIECES).into())
                };
                points.push([at(from.x, over.x, to.x), at(from.y, over.y, to.y)]);
            }
        }
        over = (!point.is_on).then_some(point);
        from = to;
    }
    points
}

impl Look {
    fn scale(self, units: i32) -> i32 {
        let units = i64::from(units) * i64::from(self.size) * i64::from(PART / 64);
        divide(units, face().units.into())
    }

    /// How much wider bold lines are.
    fn more(self) -> i32 {
        if self.is_bold {
            self.size * (PART / 64) / 24
        } else {
            0
        }
    }

    /// The closed lines around a letter, in parts of a dot.
    fn lines(self, glyph: usize) -> Vec<Vec<[i32; 2]>> {
        let outline = face().outline(glyph, DEPTH);
        let scaled = outline.into_iter().map(|line| {
            let points = line.into_iter().map(|point| {
                let (x, y) = (self.scale(point.x), self.scale(point.y));
                // A slant of one to five.
                let slant = if self.is_slanted { y.div_euclid(5) } else { 0 };
                Point {
                    x: x + slant,
                    y,
                    is_on: point.is_on,
                }
            });
            straighten(&points.collect::<Vec<_>>())
        });
        let mut lines: Vec<_> = scaled.collect();
        if self.is_bold {
            // The letter again and again, each time a little further to the right.
            let single = lines.clone();
            for i in 1..=3 {
                let step = self.more() * i / 3;
                let moved = single.iter().map(|line| {
                    let points = line.iter().map(|&[x, y]| [x + step, y]);
                    points.collect()
                });
                lines.extend(moved);
            }
        }
        lines
    }

    /// What is known about a letter without drawing it. `None` if there is no such letter.
    pub fn measure(self, code: u16) -> Option<Letter> {
        let glyph = has(code).then(|| face().glyph(code))?;
        Some(self.measure_lines(glyph, &self.lines(glyph)))
    }

    fn measure_lines(self, glyph: usize, lines: &[Vec<[i32; 2]>]) -> Letter {
        let advance = divide(
            i64::from(self.scale(face().width(glyph)) + self.more()),
            i64::from(PART / 64),
        );
        let points = || lines.iter().flatten();
        let ends = |axis: usize| {
            let values = || points().map(move |point| point[axis]);
            values().min().zip(values().max())
        };
        let (Some((left, right)), Some((bottom, top))) = (ends(0), ends(1)) else {
            return Letter {
                advance,
                ..Letter::default()
            };
        };
        let floor = |value: i32| value.div_euclid(PART);
        let ceil = |value: i32| -floor(-value);
        let part = |value: i32| value.div_euclid(PART / 64);
        Letter {
            bounds: Bounds {
                left: part(left),
                right: -part(-right),
                bottom: part(bottom),
                top: -part(-top),
            },
            advance,
            left: floor(left),
            top: ceil(top),
            wide: (ceil(right) - floor(left)) as usize,
            high: (ceil(top) - floor(bottom)) as usize,
        }
    }

    /// Draws a letter, so many 64ths of a dot further to the right. For that the image is one
    /// dot wider.
    pub fn draw(self, code: u16, further: i32) -> Option<Image> {
        let glyph = has(code).then(|| face().glyph(code))?;
        let lines = self.lines(glyph);
        let letter = self.measure_lines(glyph, &lines);
        let further = further.clamp(0, 63) * (PART / 64);
        let wide = letter.wide + usize::from(further > 0);
        let move_x = further - letter.left * PART;
        let mut dots = Vec::with_capacity(wide * letter.high);
        for row in 0..letter.high as i32 {
            let mut covered = vec![0; wide];
            for line in 0..LINES {
                let step = PART / LINES;
                let y = (letter.top - row) * PART - step * line - step / 2;
                cover(&mut covered, &crossings(&lines, y), move_x);
            }
            let all = (LINES * PART) as u32;
            let dark = |&part: &u32| ((part * DARKEST + all / 2) / all) as u8;
            dots.extend(covered.iter().map(dark));
        }
        Some(Image { wide, dots })
    }

    /// The shadow of a letter is its image without sharp edges, and larger on all sides.
    pub fn draw_shadow(self, code: u16) -> Option<Image> {
        let image = self.draw(code, 0)?;
        if image.dots.is_empty() {
            return Some(image);
        }
        let high = image.dots.len() / image.wide + 2 * BLUR;
        let wide = image.wide + 2 * BLUR;
        let mut sums = vec![0_u32; wide * high];
        for (i, &dot) in image.dots.iter().enumerate() {
            let (x, y) = (i % image.wide, i / image.wide);
            for row in y..=y + 2 * BLUR {
                for sum in &mut sums[row * wide + x..=row * wide + x + 2 * BLUR] {
                    *sum += u32::from(dot);
                }
            }
        }
        let count = ((2 * BLUR + 1) * (2 * BLUR + 1)) as u32;
        let dots = sums.into_iter().map(|sum| (sum / count) as u8).collect();
        Some(Image { wide, dots })
    }
}

impl Letter {
    /// What is known about its shadow.
    pub fn shadow(mut self) -> Self {
        if self.wide > 0 {
            let more = BLUR as i32;
            self.left -= more;
            self.top += more;
            self.wide += 2 * BLUR;
            self.high += 2 * BLUR;
            self.bounds.left -= 64 * more;
            self.bounds.right += 64 * more;
            self.bounds.bottom -= 64 * more;
            self.bounds.top += 64 * more;
        }
        self
    }
}

/// Where the lines cross a height, from left to right, and whether they go up there or down.
fn crossings(lines: &[Vec<[i32; 2]>], y: i32) -> Vec<(i32, i32)> {
    let mut crossings = Vec::new();
    for line in lines {
        for pair in line.windows(2) {
            let ([x0, y0], [x1, y1]) = (pair[0], pair[1]);
            if (y0 <= y) == (y1 <= y) {
                continue;
            }
            let (far, all) = (i64::from(y - y0), i64::from(y1 - y0));
            let part = i64::from(x1 - x0) * far;
            let (part, all) = if all < 0 { (-part, -all) } else { (part, all) };
            let turn = if y0 <= y { 1 } else { -1 };
            crossings.push((x0 + divide(part, all), turn));
        }
    }
    crossings.sort_unstable();
    crossings
}

/// Adds how much of each dot is inside, on one line.
fn cover(dots: &mut [u32], crossings: &[(i32, i32)], move_x: i32) {
    let mut turns = 0;
    for pair in crossings.windows(2) {
        turns += pair[0].1;
        if turns == 0 {
            continue;
        }
        let [from, to] = [pair[0].0, pair[1].0].map(|x| (x + move_x).max(0));
        for (i, dot) in dots.iter_mut().enumerate().skip((from / PART) as usize) {
            let left = i as i32 * PART;
            if left >= to {
                break;
            }
            *dot += (to.min(left + PART) - from.max(left)).max(0) as u32;
        }
    }
}

/// The letters that fonts of the console have: Latin, Greek and Cyrillic ones, and signs. The
/// file has more, but some of them would need far more room than programs keep.
const CODES: [std::ops::RangeInclusive<u16>; 7] = [
    0x20..=0x7E,
    0xA0..=0x17F,
    0x384..=0x3CE,
    0x401..=0x45F,
    0x2010..=0x2044,
    0x20AC..=0x20AC,
    0x2122..=0x2122,
];

fn has(code: u16) -> bool {
    CODES.iter().any(|codes| codes.contains(&code)) && face().glyph(code) != 0
}

/// All letters that there are.
pub fn codes() -> impl Iterator<Item = u16> {
    CODES.into_iter().flatten().filter(|&code| has(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Look = Look {
        size: 18 * 64,
        is_bold: false,
        is_slanted: false,
    };

    fn looks() -> impl Iterator<Item = Look> {
        (0..8).map(|i| Look {
            size: if i & 1 != 0 { 796 } else { 1152 },
            is_bold: i & 2 != 0,
            is_slanted: i & 4 != 0,
        })
    }

    fn show(image: &Image) -> String {
        let rows = image.dots.chunks(image.wide);
        let digit = |&dot: &u8| char::from_digit(dot.into(), 16).unwrap_or('?');
        let rows = rows.map(|row| row.iter().map(digit).collect::<String>());
        rows.collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn letters_look_like_letters() {
        let letter = PLAIN.draw(b'L'.into(), 0).map(|image| show(&image));
        let expected = include_str!("../tests/letters/plain-l.txt");
        assert_eq!(letter.as_deref(), Some(expected.trim_end()));
    }

    #[test]
    fn images_have_the_size_that_was_said() {
        let mut count = 0;
        for look in looks() {
            for code in codes() {
                let letter = look.measure(code).unwrap_or_default();
                for further in [0, 1, 63] {
                    let image = look.draw(code, further);
                    let image = image.map(|image| (image.wide, image.dots.len()));
                    let wide = letter.wide + usize::from(further > 0);
                    assert_eq!(image, Some((wide, wide * letter.high)), "{code:x}");
                }
                let shadow = look.draw_shadow(code).map(|image| image.dots.len());
                let told = letter.shadow();
                assert_eq!(shadow, Some(told.wide * told.high));
                count += 1;
            }
        }
        assert!(count > 8 * 400, "{count}");
    }

    #[test]
    fn all_images_are_the_same_everywhere() {
        // FNV-1a over all letters in all looks.
        let mut hash = 0xCBF2_9CE4_8422_2325_u64;
        for look in looks() {
            for code in codes() {
                for further in [0, 21] {
                    let dots = look.draw(code, further).map(|image| image.dots);
                    for dot in dots.unwrap_or_default() {
                        hash = (hash ^ u64::from(dot)).wrapping_mul(0x0100_0000_01B3);
                    }
                }
            }
        }
        assert_eq!(hash, 0xB396_2365_E027_F4DA, "{hash:#x}");
    }

    #[test]
    fn there_are_no_letters_that_the_console_would_not_have() {
        for code in [0, 0x1F, 0x7F, 0x3042, 0x4E00, 0xFFFF] {
            assert_eq!(PLAIN.measure(code), None);
        }
    }
}
