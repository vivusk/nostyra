//! Text over a picture, for the dialogs of the system.

use crate::letters::{Letters, Look, DARKEST};

pub const WHITE: u32 = 0xFF_FFFF;
pub const LIGHT: u32 = 0xC8_C8D0;
pub const DARK: u32 = 0x90_90A0;
pub const LINE_HIGH: usize = 18;
/// From the top of a line to where the letters stand.
const ASCENT: i32 = 14;
const LOOK: Look = Look {
    letters: Letters::All,
    size: 14 * 64,
    is_bold: false,
    is_slanted: false,
};
/// What is shown for letters that are missing.
const INSTEAD: u16 = b'_' as u16;

/// The code of a letter that there is.
fn code(letter: char) -> u16 {
    let code = u16::try_from(u32::from(letter)).ok();
    code.filter(|&code| LOOK.has(code)).unwrap_or(INSTEAD)
}

/// How far it is to the next letter, in 64ths of a dot.
fn advance(letter: char) -> i32 {
    if letter.is_control() {
        return 0;
    }
    LOOK.advance(code(letter)).unwrap_or(0)
}

/// Whether a line may end between two letters. Japanese has no spaces between words, but no
/// line begins with the end of a sentence.
fn may_end(before: char, after: char) -> bool {
    let is_wide = |letter: char| letter >= '\u{3000}';
    let stays = "、。，．・」』）】！？ーっゃゅょッャュョ".contains(after);
    before == ' ' || (is_wide(before) || is_wide(after)) && !stays
}

/// Cuts a text into lines that are not wider than the room.
fn cut(text: &str, room: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for line in text.lines() {
        // Where the line begins, the last place where it may end, and how wide it is up to there
        // and up to now.
        let (mut from, mut end, mut wide_to_end, mut wide) = (0, 0, 0, 0);
        let mut before = None;
        for (at, letter) in line.char_indices() {
            if before.is_some_and(|before| may_end(before, letter)) {
                (end, wide_to_end) = (at, wide);
            }
            before = Some(letter);
            let more = advance(letter);
            if wide + more > room as i32 * 64 && letter != ' ' && at > from {
                if end <= from {
                    (end, wide_to_end) = (at, wide);
                }
                lines.push(line[from..end].trim_end().to_owned());
                from = end;
                wide -= wide_to_end;
            }
            wide += more;
        }
        lines.push(line[from..].trim_end().to_owned());
    }
    lines
}

pub struct Overlay<'a> {
    picture: &'a mut [u32],
    wide: usize,
    high: usize,
}

/// `part` of 255 of `to`, the rest of `from`.
fn mix(from: u32, to: u32, part: u32) -> u32 {
    let channel = |shift: u32| {
        let (from, to) = (from >> shift & 0xFF, to >> shift & 0xFF);
        ((from * (255 - part) + to * part + 127) / 255) << shift
    };
    channel(16) | channel(8) | channel(0)
}

impl<'a> Overlay<'a> {
    pub fn new(picture: &'a mut [u32], wide: usize, high: usize) -> Self {
        Self {
            picture,
            wide,
            high,
        }
    }

    fn blend_rows(&mut self, top: usize, rows: usize, color: u32, part: u32) {
        let lines = self.picture.chunks_exact_mut(self.wide);
        for dot in lines.skip(top).take(rows).flatten() {
            *dot = mix(*dot, color, part);
        }
    }

    pub fn darken(&mut self, top: usize, rows: usize) {
        self.blend_rows(top, rows, 0x08_0810, 200);
    }

    /// Behind the row that is chosen.
    pub fn bar(&mut self, top: usize, rows: usize) {
        self.blend_rows(top, rows, 0x40_60A0, 150);
    }

    /// Behind a key that is chosen.
    pub fn field(&mut self, left: usize, top: usize, wide: usize, high: usize) {
        for line in self
            .picture
            .chunks_exact_mut(self.wide)
            .skip(top)
            .take(high)
        {
            for dot in line.iter_mut().skip(left).take(wide) {
                *dot = mix(*dot, 0x40_60A0, 220);
            }
        }
    }

    pub fn width(text: &str) -> usize {
        let wide: i32 = text.chars().map(advance).sum();
        (wide / 64) as usize
    }

    /// The end of a text that has room.
    pub fn end_of(text: &str, room: usize) -> &str {
        let mut left = room as i32 * 64;
        let fits = |&(_, letter): &(usize, char)| {
            left -= advance(letter);
            left >= 0
        };
        let start = text.char_indices().rev().take_while(fits).last();
        &text[start.map_or(text.len(), |(at, _)| at)..]
    }

    /// One line, cut where the room ends.
    pub fn text(&mut self, left: usize, top: usize, room: usize, color: u32, text: &str) {
        let mut at = left as i32 * 64;
        for letter in text.chars().filter(|letter| !letter.is_control()) {
            let Some(image) = LOOK.draw(code(letter), at % 64) else {
                continue;
            };
            let next = at + image.letter.advance;
            if next > (left + room) as i32 * 64 {
                break;
            }
            let from = at / 64 + image.letter.left;
            let rows = image.dots.chunks(image.wide.max(1));
            for (row, y) in rows.zip(top as i32 + ASCENT - image.letter.top..) {
                for (&part, x) in row.iter().zip(from..) {
                    if x >= 0 && y >= 0 && (x as usize) < self.wide && (y as usize) < self.high {
                        let dot = &mut self.picture[y as usize * self.wide + x as usize];
                        *dot = mix(*dot, color, u32::from(part) * 255 / DARKEST);
                    }
                }
            }
            at = next;
        }
    }

    fn center(&mut self, top: usize, color: u32, text: &str) {
        let wide = Self::width(text).min(self.wide);
        self.text((self.wide - wide) / 2, top, self.wide, color, text);
    }

    /// A text in the middle, and yes and no if there is an answer to choose.
    pub fn message(&mut self, text: &str, says_yes: Option<bool>) {
        self.darken(0, self.high);
        let room = self.wide - 64;
        let mut lines = cut(text, room);
        lines.truncate((self.high - 80) / LINE_HIGH);
        let high = lines.len() * LINE_HIGH;
        let top = (self.high - 48 - high) / 2;
        for (i, line) in lines.iter().enumerate() {
            self.center(top + i * LINE_HIGH, WHITE, line);
        }
        if let Some(says_yes) = says_yes {
            let top = top + high + 10;
            for (is_yes, left, name) in [(true, 170, "Yes"), (false, 280, "No")] {
                let is_chosen = is_yes == says_yes;
                let color = if is_chosen { WHITE } else { DARK };
                self.text(left, top, 60, color, name);
                if is_chosen {
                    let wide = Self::width(name);
                    let line = (top + LINE_HIGH) * self.wide + left;
                    self.picture[line..line + wide].fill(WHITE);
                }
            }
        }
    }

    /// A line at the lower end, so many lines above the last.
    pub fn line(&mut self, above: usize, text: &str) {
        self.center(self.high - (above + 1) * LINE_HIGH - 6, LIGHT, text);
    }

    /// What the buttons do, at the lower end.
    pub fn hints(&mut self, cross_accepts: bool, has_choice: bool) {
        let (accept, back) = if cross_accepts {
            ("Cross", "Circle")
        } else {
            ("Circle", "Cross")
        };
        let text = if has_choice {
            format!("{accept}: OK      {back}: Back")
        } else {
            format!("{back}: Back")
        };
        self.line(0, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_end_between_words_and_japanese_letters() {
        let lines = |text: &str, letters: usize| cut(text, letters * 14);
        assert_eq!(lines("one two three", 4), ["one two", "three"]);
        assert_eq!(lines("a\n\nb", 4), ["a", "", "b"]);
        assert_eq!(lines("セーブしました。", 4), ["セーブし", "ました。"]);
        // The point does not stand alone.
        assert_eq!(lines("あいうえ。おか", 4), ["あいう", "え。おか"]);
        assert_eq!(lines("日本 PSP", 4), ["日本", "PSP"]);
        // A word without an end is cut anywhere, and nothing is lost.
        let wide = "W".repeat(300);
        let cut = lines(&wide, 20);
        assert!(cut.iter().all(|line| Overlay::width(line) <= 280));
        assert_eq!(cut.concat(), wide);
        // Not even room for one letter.
        assert_eq!(lines("あい", 0), ["あ", "い"]);
    }

    #[test]
    fn the_end_of_a_text_is_shown() {
        assert_eq!(Overlay::end_of("あいう", 28), "いう");
        assert_eq!(Overlay::end_of("あいう", 13), "");
        assert_eq!(Overlay::end_of("あいう", 100), "あいう");
    }

    #[test]
    fn long_and_strange_texts_stay_on_the_picture() {
        let long = "word ".repeat(400);
        let wide = "W".repeat(300);
        for text in ["", "\n\n\n", "日本語 \u{7}\u{301}", &long, &wide] {
            for answer in [None, Some(true), Some(false)] {
                let mut picture = vec![0xFF_FFFF; 480 * 272];
                let mut overlay = Overlay::new(&mut picture, 480, 272);
                overlay.message(text, answer);
                overlay.hints(true, answer.is_some());
                overlay.text(470, 265, 480, WHITE, text);
                assert!(picture.iter().any(|&dot| dot != 0xFF_FFFF));
            }
        }
    }
}
