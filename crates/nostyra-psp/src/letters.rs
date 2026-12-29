//! Letters for the programs of the console and for the dialogs of the system, drawn from the
//! outlines of Noto Sans and Noto Sans JP. What comes out goes into the memory of programs, so
//! it has to be the same everywhere: everything here is done with whole numbers. The tables are
//! read as the TrueType specification has them.

use std::sync::OnceLock;

static LATIN: File = File(include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf"));
/// The letters of JIS X 0208 and a few more. How this file is made is in
/// `scripts/make-japanese-letters.py`.
static JAPANESE: File = File(include_bytes!(
    "../../../assets/fonts/NotoSansJP-Letters.ttf"
));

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

/// Which letters there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Letters {
    /// Those in [`CODES`].
    Latin,
    /// Japanese ones, and [`CODES`]. Signs that are in both files are as wide as Japanese ones.
    Japanese,
    /// All that the files have. Signs that are in both are as in Latin texts.
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub letters: Letters,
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
    /// What is known about the letter in it.
    pub letter: Letter,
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

struct File(&'static [u8]);

/// Where the tables are in a file.
struct Face {
    file: &'static File,
    glyphs: usize,
    places: usize,
    widths: usize,
    width_count: usize,
    letters: usize,
    units: i32,
}

// Reading beyond the end gives 0.
impl File {
    fn byte(&self, at: usize) -> usize {
        self.0.get(at).copied().unwrap_or(0).into()
    }

    fn short(&self, at: usize) -> usize {
        self.byte(at) << 8 | self.byte(at + 1)
    }

    fn signed(&self, at: usize) -> i32 {
        (self.short(at) as u16 as i16).into()
    }

    fn long(&self, at: usize) -> usize {
        self.short(at) << 16 | self.short(at + 2)
    }
}

fn latin() -> &'static Face {
    static FACE: OnceLock<Face> = OnceLock::new();
    FACE.get_or_init(|| Face::new(&LATIN))
}

fn japanese() -> &'static Face {
    static FACE: OnceLock<Face> = OnceLock::new();
    FACE.get_or_init(|| Face::new(&JAPANESE))
}

impl Face {
    fn new(file: &'static File) -> Self {
        let table = |name: &[u8; 4]| {
            let mut entries = (0..file.short(4)).map(|i| 12 + 16 * i);
            let entry = entries.find(|&at| file.long(at) == u32::from_be_bytes(*name) as usize);
            entry.map_or(file.0.len(), |at| file.long(at + 8))
        };
        let map = table(b"cmap");
        let mut maps = (0..file.short(map + 2)).map(|i| map + 4 + 8 * i);
        let unicode = maps.find(|&at| file.long(at) == 0x0003_0001);
        Self {
            file,
            glyphs: table(b"glyf"),
            places: table(b"loca"),
            widths: table(b"hmtx"),
            width_count: file.short(table(b"hhea") + 34).max(1),
            letters: unicode.map_or(file.0.len(), |at| map + file.long(at + 4)),
            units: (file.short(table(b"head") + 18) as i32).max(1),
        }
    }

    /// The number of the glyph for a letter. 0 if there is none.
    fn glyph(&self, code: u16) -> usize {
        let short = |at: usize| self.file.short(at);
        let (map, code) = (self.letters, usize::from(code));
        let count = short(map + 6) / 2;
        let ends = map + 14;
        // The first range that does not end before the letter.
        let (mut i, mut rest) = (0, count);
        while rest > 0 {
            let half = rest / 2;
            if short(ends + 2 * (i + half)) < code {
                i += half + 1;
                rest -= half + 1;
            } else {
                rest = half;
            }
        }
        if i == count {
            return 0;
        }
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
        self.file
            .short(self.widths + 4 * glyph.min(self.width_count - 1)) as i32
    }

    /// The outline of a glyph in the units of the file.
    fn outline(&self, glyph: usize, depth: u32) -> Outline {
        let [at, end] =
            [glyph, glyph + 1].map(|i| self.glyphs + self.file.long(self.places + 4 * i));
        if end <= at {
            return Vec::new();
        }
        let count = self.file.signed(at);
        if count >= 0 {
            self.simple(at + 10, count as usize)
        } else if depth > 0 {
            self.compound(at + 10, depth)
        } else {
            Vec::new()
        }
    }

    fn compound(&self, mut at: usize, depth: u32) -> Outline {
        let byte = |at: usize| self.file.byte(at);
        let short = |at: usize| self.file.short(at);
        let signed = |at: usize| self.file.signed(at);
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

    fn simple(&self, at: usize, count: usize) -> Outline {
        let byte = |at: usize| self.file.byte(at);
        let short = |at: usize| self.file.short(at);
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
                    value += self.file.signed(at);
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
    /// Where a letter is: the file, and its number there. `None` if there is no such letter.
    fn find(self, code: u16) -> Option<(&'static Face, usize)> {
        let find = |face: &'static Face| match face.glyph(code) {
            0 => None,
            glyph => Some((face, glyph)),
        };
        let is_usual = || CODES.iter().any(|codes| codes.contains(&code));
        match self.letters {
            Letters::Latin if is_usual() => find(latin()),
            Letters::Latin => None,
            Letters::Japanese if is_usual() => find(japanese()).or_else(|| find(latin())),
            Letters::Japanese => find(japanese()),
            Letters::All => find(latin()).or_else(|| find(japanese())),
        }
    }

    pub fn has(self, code: u16) -> bool {
        self.find(code).is_some()
    }

    /// All letters that there are.
    pub fn codes(self) -> impl Iterator<Item = u16> {
        (0..=u16::MAX).filter(move |&code| self.has(code))
    }

    fn scale(self, face: &Face, units: i32) -> i32 {
        let units = i64::from(units) * i64::from(self.size) * i64::from(PART / 64);
        divide(units, face.units.into())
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
    fn lines(self, face: &Face, glyph: usize) -> Vec<Vec<[i32; 2]>> {
        let outline = face.outline(glyph, DEPTH);
        let scaled = outline.into_iter().map(|line| {
            let points = line.into_iter().map(|point| {
                let (x, y) = (self.scale(face, point.x), self.scale(face, point.y));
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
        scaled.collect()
    }

    /// What is known about a letter without drawing it. `None` if there is no such letter.
    pub fn measure(self, code: u16) -> Option<Letter> {
        let (face, glyph) = self.find(code)?;
        let advance = self.advance_of(face, glyph);
        Some(self.measure_lines(advance, &self.lines(face, glyph)))
    }

    /// How far it is from a letter to the next one, in 64ths of a dot.
    pub fn advance(self, code: u16) -> Option<i32> {
        let (face, glyph) = self.find(code)?;
        Some(self.advance_of(face, glyph))
    }

    fn advance_of(self, face: &Face, glyph: usize) -> i32 {
        let wide = self.scale(face, face.width(glyph)) + self.more();
        divide(wide.into(), (PART / 64).into())
    }

    fn measure_lines(self, advance: i32, lines: &[Vec<[i32; 2]>]) -> Letter {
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
        let right = right + self.more();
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
        let (face, glyph) = self.find(code)?;
        let lines = self.lines(face, glyph);
        let letter = self.measure_lines(self.advance_of(face, glyph), &lines);
        let further = further.clamp(0, 63) * (PART / 64);
        let wide = letter.wide + usize::from(further > 0);
        let move_x = further - letter.left * PART;
        let mut dots = Vec::with_capacity(wide * letter.high);
        let crossings = crossings(&lines, letter.top, letter.high);
        for row in crossings.as_chunks::<{ LINES as usize }>().0 {
            let mut covered = vec![0; wide];
            for line in row {
                cover(&mut covered, line, move_x, self.more());
            }
            let all = (LINES * PART) as u32;
            let dark = |&part: &u32| ((part * DARKEST + all / 2) / all) as u8;
            dots.extend(covered.iter().map(dark));
        }
        Some(Image { letter, wide, dots })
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
        Some(Image {
            letter: image.letter.shadow(),
            wide,
            dots,
        })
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

/// Where a line around a letter goes through a height, and whether it goes up there or down.
type Crossing = (i32, i32);

/// The crossings at each height that is looked at, from the top row of dots down, and there from
/// left to right.
fn crossings(lines: &[Vec<[i32; 2]>], top: i32, rows: usize) -> Vec<Vec<Crossing>> {
    const STEP: i32 = PART / LINES;
    let mut crossings = vec![Vec::new(); rows * LINES as usize];
    let first = top * PART - STEP / 2;
    for pair in lines.iter().flat_map(|line| line.windows(2)) {
        let ([x0, y0], [x1, y1]) = (pair[0], pair[1]);
        // From the lower end on, but not the upper end itself.
        let from = (first - y0.max(y1)).div_euclid(STEP) + 1;
        let to = (first - y0.min(y1)).div_euclid(STEP);
        for i in from.max(0)..=to {
            let Some(crossings) = crossings.get_mut(i as usize) else {
                break;
            };
            let y = first - i * STEP;
            let (far, all) = (i64::from(y - y0), i64::from(y1 - y0));
            let part = i64::from(x1 - x0) * far;
            let (part, all) = if all < 0 { (-part, -all) } else { (part, all) };
            let turn = if y0 <= y { 1 } else { -1 };
            crossings.push((x0 + divide(part, all), turn));
        }
    }
    for crossings in &mut crossings {
        crossings.sort_unstable();
    }
    crossings
}

/// Adds how much of each dot is inside, on one line. Everything reaches `more` further to the
/// right.
fn cover(dots: &mut [u32], crossings: &[Crossing], move_x: i32, more: i32) {
    let (mut turns, mut done) = (0, 0);
    for pair in crossings.windows(2) {
        turns += pair[0].1;
        if turns == 0 {
            continue;
        }
        let from = (pair[0].0 + move_x).max(done);
        let to = (pair[1].0 + move_x + more).max(from);
        done = to;
        for (i, dot) in dots.iter_mut().enumerate().skip((from / PART) as usize) {
            let left = i as i32 * PART;
            if left >= to {
                break;
            }
            *dot += (to.min(left + PART) - from.max(left)).max(0) as u32;
        }
    }
}

/// The letters that Latin fonts of the console have: Latin, Greek and Cyrillic ones, and signs. The
/// file has more, but some of them would need far more room than programs keep. Which
/// ones these are is our own choice.
const CODES: [std::ops::RangeInclusive<u16>; 7] = [
    0x20..=0x7E,
    0xA0..=0x17F,
    0x384..=0x3CE,
    0x401..=0x45F,
    0x2010..=0x2044,
    0x20AC..=0x20AC,
    0x2122..=0x2122,
];

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Look = Look {
        letters: Letters::Latin,
        size: 18 * 64,
        is_bold: false,
        is_slanted: false,
    };

    fn looks() -> impl Iterator<Item = Look> {
        (0..8).map(|i| Look {
            letters: Letters::Latin,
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

    const JAPANESE: Look = Look {
        letters: Letters::Japanese,
        ..PLAIN
    };

    fn hash(looks: impl Iterator<Item = Look>) -> u64 {
        // FNV-1a over all letters.
        let mut hash = 0xCBF2_9CE4_8422_2325_u64;
        for look in looks {
            for code in look.codes() {
                for further in [0, 21] {
                    let dots = look.draw(code, further).map(|image| image.dots);
                    for dot in dots.unwrap_or_default() {
                        hash = (hash ^ u64::from(dot)).wrapping_mul(0x0100_0000_01B3);
                    }
                }
            }
        }
        hash
    }

    #[test]
    fn letters_look_like_letters() {
        for (look, code, expected) in [
            (PLAIN, 'L', include_str!("../tests/letters/plain-l.txt")),
            (
                JAPANESE,
                '永',
                include_str!("../tests/letters/eternity.txt"),
            ),
        ] {
            // Git may have checked the file out with the line ends of Windows.
            let expected = expected.replace("\r\n", "\n");
            let letter = look.draw(code as u16, 0).map(|image| show(&image));
            assert_eq!(letter.as_deref(), Some(expected.trim_end()));
        }
    }

    #[test]
    fn images_have_the_size_that_was_said() {
        let mut count = 0;
        for look in looks().chain([JAPANESE]) {
            for code in look.codes() {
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
        assert!(count > 8 * 400 + 7_800, "{count}");
    }

    #[test]
    fn all_images_are_the_same_everywhere() {
        for (hash, expected) in [
            (hash(looks()), 0x6F97_1F9D_B017_E698),
            (hash([JAPANESE].into_iter()), 0xAF63_2EDB_1C56_3B5F),
        ] {
            assert_eq!(hash, expected, "{hash:#x}");
        }
    }

    #[test]
    fn there_are_no_letters_that_the_console_would_not_have() {
        for code in [0, 0x1F, 0x7F, 0x3042, 0x4E00, 0xFFFF] {
            assert_eq!(PLAIN.measure(code), None);
        }
        for code in [0, 0x1F, 0x7F, 0xAC00, 0xE000, 0xFFFF] {
            assert_eq!(JAPANESE.measure(code), None);
        }
    }

    #[test]
    fn japanese_letters_are_as_wide_as_they_are_high() {
        for letter in "あんアン、。ー永龍熙①㈱Ａ".chars() {
            let code = letter as u16;
            assert_eq!(JAPANESE.advance(code), Some(JAPANESE.size), "{letter}");
        }
        assert_eq!(JAPANESE.advance('ｱ' as u16), Some(JAPANESE.size / 2));
        assert_eq!(JAPANESE.advance('A' as u16), PLAIN.advance('A' as u16));
    }
}
