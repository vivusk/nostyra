//! Text over a picture, for the dialogs of the system.

use std::sync::OnceLock;

use fontdue::{Font, FontSettings};

pub const WHITE: u32 = 0xFF_FFFF;
pub const LIGHT: u32 = 0xC8_C8D0;
pub const DARK: u32 = 0x90_90A0;
pub const LINE_HIGH: usize = 18;
const SIZE: f32 = 14.0;
/// From the top of a line to where the letters stand.
const ASCENT: i32 = 14;

fn font() -> Option<&'static Font> {
    static FONT: OnceLock<Option<Font>> = OnceLock::new();
    let bytes: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf");
    let load = || Font::from_bytes(bytes, FontSettings::default()).ok();
    FONT.get_or_init(load).as_ref()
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
        let advance = |letter| font().map_or(0.0, |font| font.metrics(letter, SIZE).advance_width);
        text.chars().map(advance).sum::<f32>() as usize
    }

    /// One line, cut where the room ends.
    pub fn text(&mut self, left: usize, top: usize, room: usize, color: u32, text: &str) {
        let Some(font) = font() else {
            return;
        };
        let mut at = left as f32;
        for letter in text.chars().filter(|letter| !letter.is_control()) {
            let (metrics, dots) = font.rasterize(letter, SIZE);
            if at + metrics.advance_width > (left + room) as f32 {
                break;
            }
            let x = at as i32 + metrics.xmin;
            let y = top as i32 + ASCENT - metrics.ymin - metrics.height as i32;
            for (i, &part) in dots.iter().enumerate() {
                let x = x + (i % metrics.width) as i32;
                let y = y + (i / metrics.width) as i32;
                if x >= 0 && y >= 0 && (x as usize) < self.wide && (y as usize) < self.high {
                    let dot = &mut self.picture[y as usize * self.wide + x as usize];
                    *dot = mix(*dot, color, part.into());
                }
            }
            at += metrics.advance_width;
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
        let mut lines = Vec::new();
        for line in text.lines() {
            let mut now = String::new();
            for word in line.split(' ') {
                let longer = if now.is_empty() {
                    word.to_owned()
                } else {
                    format!("{now} {word}")
                };
                if Self::width(&longer) > room && !now.is_empty() {
                    lines.push(std::mem::replace(&mut now, word.to_owned()));
                } else {
                    now = longer;
                }
            }
            lines.push(now);
        }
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
