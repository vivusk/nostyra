//! The library for fonts. The console has a number of them inside. Nobody may copy those, so
//! programs get letters from Noto Sans and Noto Sans JP instead, in the same sizes and under the
//! same names, by which programs look for them. What the functions return when, and which font comes out
//! of a search, is from the same calls in PPSSPP.

use std::sync::OnceLock;

use super::{errors, object};
use crate::clock::MICROSECOND;
use crate::console::Console;
use crate::letters::{Letter, Letters, Look};

const BAD_LIBRARY: u32 = 0x8046_0002;
const BAD_ARGUMENT: u32 = 0x8046_0003;
const NO_FILE: u32 = 0x8046_0005;
const TOO_MANY: u32 = 0x8046_0009;
/// How often a font can be open at the same time.
const MOST_OPENS: u32 = 4;

/// Dots per inch, in both directions, if a program does not say anything else.
const DOTS: f32 = 128.0;
const POINTS: f32 = 72.0;
/// What is shown for letters that a font does not have.
const INSTEAD: u32 = b'_' as u32;

/// What it takes to look at the outline of a letter, and to draw one. Not measured on a
/// console, but as long as it takes here: a program cannot ask for more than there is time for.
const LOOK_TIME: u64 = 5 * MICROSECOND;
const DRAW_TIME: u64 = 40 * MICROSECOND;

/// One of the fonts inside.
struct Style {
    /// Lines from line to line, in points.
    size: f32,
    family: u16,
    style: u16,
    language: u16,
    country: u16,
    name: &'static str,
    file: &'static str,
}

/// The language of the font with Japanese letters.
const JAPANESE: u16 = 1;
const SANS: u16 = 1;
const SERIF: u16 = 2;
const LARGE: f32 = 10.125;
const SMALL: f32 = 7.0;

const fn latin(size: f32, family: u16, style: u16, file: &'static str) -> Style {
    let name = if family == SANS {
        "FTT-NewRodin Pro Latin"
    } else {
        "FTT-Matisse Pro Latin"
    };
    Style {
        size,
        family,
        style,
        language: 2,
        country: 1,
        name,
        file,
    }
}

/// What sceFontGetFontList says on PPSSPP. Programs look for fonts by these numbers and names.
/// Styles: 1 is regular, 2 slanted, 5 bold, 6 bold and slanted.
static STYLES: [Style; 18] = [
    Style {
        size: LARGE,
        family: SANS,
        style: 103,
        language: JAPANESE,
        country: 1,
        name: "FTT-NewRodin Pro DB",
        file: "jpn0.pgf",
    },
    latin(LARGE, SANS, 1, "ltn0.pgf"),
    latin(LARGE, SERIF, 1, "ltn1.pgf"),
    latin(LARGE, SANS, 2, "ltn2.pgf"),
    latin(LARGE, SERIF, 2, "ltn3.pgf"),
    latin(LARGE, SANS, 5, "ltn4.pgf"),
    latin(LARGE, SERIF, 5, "ltn5.pgf"),
    latin(LARGE, SANS, 6, "ltn6.pgf"),
    latin(LARGE, SERIF, 6, "ltn7.pgf"),
    latin(SMALL, SANS, 1, "ltn8.pgf"),
    latin(SMALL, SERIF, 1, "ltn9.pgf"),
    latin(SMALL, SANS, 2, "ltn10.pgf"),
    latin(SMALL, SERIF, 2, "ltn11.pgf"),
    latin(SMALL, SANS, 5, "ltn12.pgf"),
    latin(SMALL, SERIF, 5, "ltn13.pgf"),
    latin(SMALL, SANS, 6, "ltn14.pgf"),
    latin(SMALL, SERIF, 6, "ltn15.pgf"),
    Style {
        size: LARGE,
        family: SANS,
        style: 1,
        language: 3,
        country: 3,
        name: "AsiaNHH(512Johab)",
        file: "kr0.pgf",
    },
];

/// Bytes of a description: five numbers with a point, six short ones, two names, two words.
const STYLE_SIZE: u32 = 168;

impl Style {
    fn look(&self) -> Look {
        Look {
            letters: if self.language == JAPANESE {
                Letters::Japanese
            } else {
                Letters::Latin
            },
            size: (self.size * DOTS / POINTS * 64.0) as i32,
            is_bold: matches!(self.style, 5 | 6),
            is_slanted: matches!(self.style, 2 | 6),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(STYLE_SIZE as usize);
        for value in [self.size, self.size, DOTS, DOTS, 0.0] {
            bytes.extend(value.to_le_bytes());
        }
        let numbers = [self.family, self.style, 0, self.language, 0, self.country];
        for value in numbers {
            bytes.extend(value.to_le_bytes());
        }
        for text in [self.name, self.file] {
            let end = bytes.len() + 64;
            bytes.extend(text.as_bytes());
            bytes.resize(end, 0);
        }
        bytes.resize(STYLE_SIZE as usize, 0);
        bytes
    }
}

/// What a program looks for. 0 and empty names mean that it does not matter.
struct Wish {
    size: [f32; 2],
    dots: [f32; 2],
    weight: f32,
    family: u16,
    style: u16,
    language: u16,
    country: u16,
    name: String,
    file: String,
}

impl Wish {
    fn read(c: &mut Console, at: u32) -> Self {
        let float = |i: u32| f32::from_bits(c.read_word(at.wrapping_add(4 * i)));
        let [wide, high, dots_wide, dots_high, weight] = [0, 1, 2, 3, 4].map(float);
        let name = c.read_text(at.wrapping_add(32), 64);
        let file = c.read_text(at.wrapping_add(96), 64);
        let bytes = c.read_bytes(at.wrapping_add(20), 12);
        let number = |i: usize| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]);
        let or_usual = |dots: f32| if dots == 0.0 { DOTS } else { dots };
        Self {
            size: [wide, high],
            dots: [dots_wide, dots_high].map(or_usual),
            weight,
            family: number(0),
            style: number(1),
            language: number(3),
            country: number(5),
            name,
            file,
        }
    }

    /// Whether each thing that it wants is there. `None` if it does not matter.
    fn answers(&self, style: &Style) -> [Option<bool>; 6] {
        let number = |mine: u16, its: u16| (mine != 0).then_some(mine == its);
        let text = |mine: &str, its: &str| (!mine.is_empty()).then_some(mine == its);
        [
            number(self.family, style.family),
            number(self.style, style.style),
            number(self.language, style.language),
            number(self.country, style.country),
            text(&self.name, style.name),
            text(&self.file, style.file),
        ]
    }

    /// The first font that is exactly like this.
    fn exact(&self) -> Option<usize> {
        let fits = |wish: f32, size: f32| wish == 0.0 || wish == size;
        STYLES.iter().position(|style| {
            let has_size = self.size.iter().all(|&size| fits(size, style.size));
            let answers = self.answers(style);
            has_size && self.weight == 0.0 && !answers.contains(&Some(false))
        })
    }

    /// The font that has most of it. Of those, the one with the nearest size, or the last one
    /// if the size does not matter.
    fn nearest(&self) -> usize {
        let count = |style: &Style| {
            let answers = self.answers(style);
            answers.iter().filter(|&&it| it == Some(true)).count()
        };
        let most = STYLES.iter().map(count).max().unwrap_or(0);
        let best = STYLES.iter().enumerate();
        let mut best = best.filter(|(_, style)| count(style) == most);
        let far = |style: &Style| {
            let sides = self.size.iter().zip(self.dots);
            let sides = sides.filter(|(&size, _)| size != 0.0);
            sides
                .map(|(size, dots)| (size * dots - style.size * DOTS).abs())
                .sum::<f32>()
        };
        let found = if self.size != [0.0; 2] {
            best.min_by(|(_, a), (_, b)| far(a).total_cmp(&far(b)))
        } else if most > 0 {
            best.next_back()
        } else {
            None
        };
        found.map_or(0, |(number, _)| number)
    }
}

// A library: what is shown for letters that are not there, and dots per inch in both
// directions, and how many fonts it may have open. A font: its library, its number, whether a
// program brought it, and how often it is open.

impl Console {
    fn has_library(&mut self, uid: u32) -> bool {
        self.kernel.object(object::LETTERS, uid).is_some()
    }

    fn style_of(&mut self, uid: u32) -> Option<&'static Style> {
        let font = self.kernel.object(object::FONT, uid)?;
        STYLES.get(font.values[1] as usize)
    }

    /// What a function that returns something else has to say about errors.
    fn tell_error(&mut self, at: u32, error: u32) {
        if at != 0 {
            self.write_word(at, error);
        }
    }

    /// The code of a letter, or of the one that is shown instead.
    fn known_letter(&mut self, uid: u32, code: u32) -> Option<(Look, u16)> {
        let look = self.style_of(uid)?.look();
        let library = self.kernel.object(object::FONT, uid)?.values[0];
        let library = self.kernel.object(object::LETTERS, library);
        let instead = library.map_or(INSTEAD, |library| library.values[0]);
        let known = [code, instead].map(|code| code as u16);
        // The end of a text is not a letter that is missing.
        let known = if known[0] == 0 { &known[..1] } else { &known };
        let code = known.iter().find(|&&code| look.has(code));
        Some((look, code.copied().unwrap_or(0)))
    }

    /// Opens a font for the library in the first argument. Who opens one that is open already
    /// gets the same number.
    fn open_font(&mut self, number: u32, is_own: bool) -> u32 {
        let (library, error) = (self.a(0), self.a(3));
        let most = self.kernel.object(object::LETTERS, library);
        let most = most.map_or(0, |library| library.values[3]);
        let fonts = self.kernel.objects.iter_mut();
        let mut fonts = fonts.filter(|it| it.kind == object::FONT && it.values[0] == library);
        let mut count = 0;
        let same = fonts.find(|font| {
            count += 1;
            !is_own && font.values[1..=2] == [number, 0]
        });
        let has_room = match same {
            Some(font) if font.values[3] < MOST_OPENS => {
                font.values[3] += 1;
                return font.uid;
            }
            Some(_) => false,
            None => count < most,
        };
        let values = [library, number, is_own.into(), 1];
        let uid = has_room.then(|| self.kernel.add(object::FONT, [0; 32], values));
        uid.flatten().unwrap_or_else(|| {
            self.tell_error(error, TOO_MANY);
            0
        })
    }
}

pub fn new_library(c: &mut Console) -> u32 {
    let (data, error) = (c.a(0), c.a(1));
    if data == 0 {
        return errors::ILLEGAL_RANGE;
    }
    let most = c.read_word(data.wrapping_add(4));
    let values = [INSTEAD, DOTS.to_bits(), DOTS.to_bits(), most];
    let uid = c.kernel.add(object::LETTERS, [0; 32], values);
    c.tell_error(error, if uid.is_some() { 0 } else { TOO_MANY });
    uid.unwrap_or(0)
}

pub fn end_library(c: &mut Console) -> u32 {
    let uid = c.a(0);
    c.kernel.remove(object::LETTERS, uid);
    for font in &mut c.kernel.objects {
        if font.kind == object::FONT && font.values[0] == uid {
            *font = super::Object::default();
        }
    }
    0
}

/// Checks the library in the first argument. The error goes to where the program wants it.
fn check_library(c: &mut Console, error_at: u32) -> bool {
    let is_there = c.has_library(c.a(0));
    c.tell_error(error_at, if is_there { 0 } else { BAD_LIBRARY });
    is_there
}

pub fn count(c: &mut Console) -> u32 {
    if c.a(1) == 0 {
        return BAD_ARGUMENT;
    }
    if check_library(c, c.a(1)) {
        STYLES.len() as u32
    } else {
        0
    }
}

pub fn list(c: &mut Console) -> u32 {
    let (to, count) = (c.a(1), c.a(2) as usize);
    if !c.has_library(c.a(0)) {
        return BAD_LIBRARY;
    }
    if to == 0 {
        return BAD_ARGUMENT;
    }
    let bytes: Vec<u8> = STYLES.iter().take(count).flat_map(Style::bytes).collect();
    c.write_bytes(to, &bytes);
    0
}

pub fn style_by_number(c: &mut Console) -> u32 {
    let (to, number) = (c.a(1), c.a(2) as usize);
    if !c.has_library(c.a(0)) {
        return BAD_LIBRARY;
    }
    let Some(style) = STYLES.get(number).filter(|_| to != 0) else {
        return BAD_ARGUMENT;
    };
    c.write_bytes(to, &style.bytes());
    0
}

pub fn find(c: &mut Console) -> u32 {
    if !check_library(c, c.a(2)) {
        return u32::MAX;
    }
    let found = Wish::read(c, c.a(1)).exact();
    found.map_or(u32::MAX, |number| number as u32)
}

pub fn find_nearest(c: &mut Console) -> u32 {
    if !check_library(c, c.a(2)) {
        return u32::MAX;
    }
    Wish::read(c, c.a(1)).nearest() as u32
}

pub fn open(c: &mut Console) -> u32 {
    let (number, error) = (c.a(1), c.a(3));
    if !check_library(c, error) {
        return 0;
    }
    if number as usize >= STYLES.len() {
        c.tell_error(error, BAD_ARGUMENT);
        return 0;
    }
    c.open_font(number, false)
}

/// A program may bring its own fonts. Nobody can read them here yet: it gets the first one
/// that is inside, so that there is something to read.
fn open_instead(c: &mut Console) -> u32 {
    c.say("The program's own font is not supported; another one is used");
    c.open_font(0, true)
}

pub fn open_file(c: &mut Console) -> u32 {
    let (path, error) = (c.a(1), c.a(3));
    if !check_library(c, error) {
        return 0;
    }
    let path = c.path(path);
    if c.look(&path).is_none() {
        c.tell_error(error, NO_FILE);
        return 0;
    }
    open_instead(c)
}

pub fn open_memory(c: &mut Console) -> u32 {
    if !check_library(c, c.a(3)) {
        return 0;
    }
    open_instead(c)
}

pub fn close(c: &mut Console) -> u32 {
    let uid = c.a(0);
    match c.kernel.object(object::FONT, uid) {
        Some(font) if font.values[3] > 1 => font.values[3] -= 1,
        _ => {
            c.kernel.remove(object::FONT, uid);
        }
    }
    0
}

pub fn set_instead(c: &mut Console) -> u32 {
    let (uid, code) = (c.a(0), c.a(1));
    let Some(library) = c.kernel.object(object::LETTERS, uid) else {
        return BAD_LIBRARY;
    };
    library.values[0] = code & 0xFFFF;
    0
}

pub fn set_dots(c: &mut Console) -> u32 {
    let (uid, dots) = (c.a(0), [c.cpu.f[12], c.cpu.f[13]]);
    let Some(library) = c.kernel.object(object::LETTERS, uid) else {
        return BAD_LIBRARY;
    };
    for (old, new) in library.values[1..3].iter_mut().zip(dots) {
        *old = new;
    }
    0
}

/// Dots per point of a library, across (0) or down (1).
fn dots_per_point(c: &mut Console, side: usize) -> f32 {
    let uid = c.a(0);
    let library = c.kernel.object(object::LETTERS, uid);
    let dots = library.map_or(DOTS, |library| f32::from_bits(library.values[1 + side]));
    dots / POINTS
}

fn convert(c: &mut Console, side: usize, to_dots: bool) -> u32 {
    let value = f32::from_bits(c.cpu.f[12]);
    let factor = dots_per_point(c, side);
    let is_there = check_library(c, c.a(1));
    let result = match (is_there, to_dots) {
        (false, _) => 0.0,
        (true, true) => value * factor,
        (true, false) => value / factor,
    };
    // What is not a number looks different on different computers.
    let result = if result.is_nan() {
        f32::INFINITY
    } else {
        result
    };
    c.cpu.f[0] = result.to_bits();
    0
}

pub fn to_dots_across(c: &mut Console) -> u32 {
    convert(c, 0, true)
}

pub fn to_dots_down(c: &mut Console) -> u32 {
    convert(c, 1, true)
}

pub fn to_points_across(c: &mut Console) -> u32 {
    convert(c, 0, false)
}

pub fn to_points_down(c: &mut Console) -> u32 {
    convert(c, 1, false)
}

/// The ten numbers about a letter, in 64ths of a dot: its size, how far up and down it
/// reaches, where it begins in a line and in a column, and how far it is to the next one.
fn numbers(look: Look, letter: &Letter) -> [i32; 10] {
    let bounds = letter.bounds;
    let (wide, high) = (bounds.right - bounds.left, bounds.top - bounds.bottom);
    [
        wide,
        high,
        bounds.top,
        bounds.bottom,
        bounds.left,
        bounds.top,
        -wide / 2,
        (look.size - high) / 2,
        letter.advance,
        look.size,
    ]
}

/// The largest numbers of all letters, the largest image, and how many letters there are.
type Largest = ([i32; 10], [usize; 2], u32);

/// The same for the font with Japanese letters, the first one. To look at all of them takes as
/// long as several pictures.
const LARGEST_JAPANESE: Largest = (
    [1675, 1307, 1147, -288, 821, 1147, -23, 552, 1779, 1152],
    [27, 21],
    7795,
);

/// The same for each font whenever somebody asks, and slow to find out.
fn largest_of(number: usize) -> Option<Largest> {
    static KNOWN: [OnceLock<Largest>; STYLES.len()] = [const { OnceLock::new() }; STYLES.len()];
    let style = STYLES.get(number)?;
    if style.language == JAPANESE {
        return Some(LARGEST_JAPANESE);
    }
    Some(*KNOWN.get(number)?.get_or_init(|| largest(style.look())))
}

/// How far letters reach down is the lowest number, not the largest. A space has nothing that
/// could be large.
fn largest(look: Look) -> Largest {
    let (mut most, mut size, mut count) = ([i32::MIN; 10], [0; 2], 0);
    most[3] = 0;
    for letter in look.codes().filter_map(|code| look.measure(code)) {
        count += 1;
        if letter.wide == 0 {
            continue;
        }
        let numbers = numbers(look, &letter);
        for (i, (most, value)) in most.iter_mut().zip(numbers).enumerate() {
            *most = if i == 3 {
                value.min(*most)
            } else {
                value.max(*most)
            };
        }
        size = [size[0].max(letter.wide), size[1].max(letter.high)];
    }
    (most, size, count)
}

pub fn describe(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    let font = c.kernel.object(object::FONT, uid);
    let number = font.map_or(usize::MAX, |font| font.values[1] as usize);
    let (Some(style), Some(largest)) = (STYLES.get(number), largest_of(number)) else {
        return BAD_ARGUMENT;
    };
    if to == 0 {
        return BAD_ARGUMENT;
    }
    let (numbers, [wide, high], count) = largest;
    let mut bytes = Vec::with_capacity(264);
    for value in numbers {
        bytes.extend(value.to_le_bytes());
    }
    for value in numbers {
        bytes.extend((value as f32 / 64.0).to_le_bytes());
    }
    bytes.extend((wide as u16).to_le_bytes());
    bytes.extend((high as u16).to_le_bytes());
    bytes.extend(count.to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend(style.bytes());
    // Bits per dot.
    bytes.extend(4_u32.to_le_bytes());
    c.write_bytes(to, &bytes);
    0
}

/// The letter that a function is about, or its shadow.
fn letter(c: &mut Console, is_shadow: bool) -> Option<(Look, Letter)> {
    c.clock += LOOK_TIME;
    if c.a(2) == 0 {
        return None;
    }
    let (look, code) = c.known_letter(c.a(0), c.a(1))?;
    let letter = look.measure(code);
    let letter = letter.map(|letter| if is_shadow { letter.shadow() } else { letter });
    Some((look, letter.unwrap_or_default()))
}

fn write_letter(c: &mut Console, is_shadow: bool) -> u32 {
    let to = c.a(2);
    let Some((look, letter)) = letter(c, is_shadow) else {
        return BAD_ARGUMENT;
    };
    let mut values = vec![
        letter.wide as i32,
        letter.high as i32,
        letter.left,
        letter.top,
    ];
    if letter == Letter::default() {
        values.resize(14, 0);
    } else {
        values.extend(numbers(look, &letter));
    }
    values.push(0);
    let bytes: Vec<u8> = values.into_iter().flat_map(i32::to_le_bytes).collect();
    c.write_bytes(to, &bytes);
    0
}

pub fn letter_numbers(c: &mut Console) -> u32 {
    write_letter(c, false)
}

pub fn shadow_numbers(c: &mut Console) -> u32 {
    write_letter(c, true)
}

fn write_size(c: &mut Console, is_shadow: bool) -> u32 {
    let to = c.a(2);
    let Some((_, letter)) = letter(c, is_shadow) else {
        return BAD_ARGUMENT;
    };
    c.write_word(to, letter.wide as u32 | (letter.high as u32) << 16);
    0
}

pub fn letter_size(c: &mut Console) -> u32 {
    write_size(c, false)
}

pub fn shadow_size(c: &mut Console) -> u32 {
    write_size(c, true)
}

/// Where a program wants the image of a letter.
struct Canvas {
    format: u32,
    /// In 64ths of a dot.
    x: i32,
    y: i32,
    wide: i32,
    high: i32,
    row_size: i32,
    at: u32,
}

impl Canvas {
    fn read(c: &Console, at: u32) -> Self {
        let [format, x, y, size, row_size, data] =
            [0, 4, 8, 12, 16, 20].map(|i| c.read_word(at.wrapping_add(i)));
        Self {
            format,
            x: x as i32,
            y: y as i32,
            wide: (size & 0xFFFF) as i32,
            high: (size >> 16) as i32,
            row_size: (row_size & 0xFFFF) as i32,
            at: data,
        }
    }
}

/// Adds the image to what is there already. Of the canvas, only a part may be drawn on: from
/// where, and how many dots.
fn draw(c: &mut Console, is_shadow: bool, part: Option<[i32; 4]>) -> u32 {
    if c.a(2) == 0 {
        return BAD_ARGUMENT;
    }
    let canvas = Canvas::read(c, c.a(2));
    let Some((look, code)) = c.known_letter(c.a(0), c.a(1)) else {
        return BAD_ARGUMENT;
    };
    // Two dots in a byte, or up to four bytes for each.
    let bits = match canvas.format {
        0 | 1 => 4,
        2 => 8,
        3 => 24,
        4 => 32,
        _ => {
            c.say("Letters in an unknown format");
            return 0;
        }
    };
    c.clock += DRAW_TIME;
    let image = if is_shadow {
        look.draw_shadow(code)
    } else {
        look.draw(code, canvas.x & 63)
    };
    let Some(image) = image.filter(|image| image.wide > 0) else {
        return 0;
    };
    let [left, top] = [canvas.x >> 6, canvas.y >> 6];
    let [from_x, from_y, wide, high] = part.unwrap_or([0, 0, canvas.wide, canvas.high]);
    let columns = from_x.max(0)..from_x.saturating_add(wide).min(canvas.wide);
    let rows = from_y.max(0)..from_y.saturating_add(high).min(canvas.high);
    for (dots, y) in image.dots.chunks(image.wide).zip(top..) {
        if !rows.contains(&y) {
            continue;
        }
        let start = canvas.at.wrapping_add(y as u32 * canvas.row_size as u32);
        let mut row = c.read_bytes(start, canvas.row_size as usize);
        for (&dot, x) in dots.iter().zip(left..) {
            if !columns.contains(&x) || dot == 0 {
                continue;
            }
            let at = x as usize * bits / 8;
            if bits == 4 {
                // Which half of the byte comes first is what the two formats differ in.
                let shift = 4 * (x as u32 & 1 ^ canvas.format);
                if let Some(byte) = row.get_mut(at) {
                    let sum = (*byte >> shift & 15) + dot;
                    *byte = *byte & !(15 << shift) | sum.min(15) << shift;
                }
            } else if let Some(bytes) = row.get_mut(at..at + bits / 8) {
                for byte in bytes {
                    *byte = byte.saturating_add(17 * dot);
                }
            }
        }
        c.write_bytes(start, &row);
    }
    0
}

pub fn draw_letter(c: &mut Console) -> u32 {
    draw(c, false, None)
}

pub fn draw_shadow(c: &mut Console) -> u32 {
    draw(c, true, None)
}

fn part(c: &Console) -> Option<[i32; 4]> {
    Some([3, 4, 5, 6].map(|i| c.a(i) as i32))
}

pub fn draw_part(c: &mut Console) -> u32 {
    draw(c, false, part(c))
}

pub fn draw_part_of_shadow(c: &mut Console) -> u32 {
    draw(c, true, part(c))
}

/// Nothing is kept that would have to be thrown away.
pub fn flush(c: &mut Console) -> u32 {
    let uid = c.a(0);
    c.style_of(uid).map_or(BAD_ARGUMENT, |_| 0)
}

/// Fonts take no memory of the program here.
pub fn memory_size(c: &mut Console) -> u32 {
    check_library(c, c.a(2));
    0
}

#[cfg(test)]
#[path = "fonts_tests.rs"]
#[allow(clippy::expect_used)]
mod tests;
