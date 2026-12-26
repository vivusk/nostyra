//! The keyboard on the screen, for names and other short texts, and the dialogs for what this
//! console does not have: a network, a browser, pictures of the screen.
//!
//! The structure is from `psputility_osk.h` of the PSPSDK. How long a text may be, what is
//! written and what the functions return is from the same calls in PPSSPP. The keys and their
//! order are our own.

use super::dialog::{ask, button, cross_accepts, end, latest, start, step, MESSAGE_CLOSES};
use super::{errors, Dialog, Kernel};
use crate::console::{Console, HIGH, WIDE};
use crate::overlay::{Overlay, DARK, LIGHT, LINE_HIGH, WHITE};

/// The size of the parameters.
const SIZE: u32 = 64;
/// Letters of a text, and a zero.
pub const MOST_LETTERS: usize = 256;
const COLUMNS: usize = 12;
const ROWS: usize = 4;
/// Where the choice is at first, if that is a key: the first letter.
const FIRST_LETTER: usize = COLUMNS;

const PAGES: [[&str; ROWS]; 5] = [
    [
        "1234567890-_",
        "qwertyuiop[]",
        "asdfghjkl;'#",
        "zxcvbnm,./=\\",
    ],
    [
        "1234567890-_",
        "QWERTYUIOP{}",
        "ASDFGHJKL:\"@",
        "ZXCVBNM<>?+|",
    ],
    [
        "!$%&*()^`~€£",
        "àâäáãåæçèéêë",
        "ìíîïñòóôõöøß",
        "ùúûüýÿ¡¿«»°§",
    ],
    [
        "1234567890-_",
        "абвгдеёжзийк",
        "лмнопрстуфхц",
        "чшщъыьэюя,.?",
    ],
    [
        "1234567890-_",
        "АБВГДЕЁЖЗИЙК",
        "ЛМНОПРСТУФХЦ",
        "ЧШЩЪЫЬЭЮЯ,.?",
    ],
];

/// Keys that a program can ask for. The Japanese ones that are the same letters count, too.
mod kind {
    pub const DIGITS: u32 = 0x101;
    pub const SIGNS: u32 = 0x202;
    pub const SMALL: u32 = 0x404;
    pub const LARGE: u32 = 0x808;
    pub const SMALL_RUSSIAN: u32 = 0x1_0000;
    pub const LARGE_RUSSIAN: u32 = 0x2_0000;
    /// Addresses of web pages.
    pub const ADDRESS: u32 = 0x8_0000;
    /// What there are keys for.
    pub const KNOWN: u32 = 0xB_0F0F;
    /// Letters with accents and such, for programs that take everything.
    pub const OTHERS: u32 = 1 << 31;
}

/// The values of the dialog.
mod value {
    /// What the program gets.
    pub const RESULT: usize = 0;
    pub const PAGE: usize = 1;
}

mod answer {
    pub const CANCELLED: u32 = 1;
    pub const CHANGED: u32 = 2;
}

/// Buttons that only the keyboard needs.
const SELECT: u32 = 1;
const START: u32 = 8;
const TRIANGLE: u32 = 0x1000;
const SQUARE: u32 = 0x8000;

fn keyboard(kernel: &mut Kernel) -> &mut Dialog {
    &mut kernel.keyboard
}

/// What the program wants to know.
struct Request {
    /// Where that is.
    at: u32,
    kinds: u32,
    question: u32,
    text: u32,
    /// Letters without the zero.
    most: usize,
}

fn class(letter: char) -> u32 {
    match letter {
        '0'..='9' => kind::DIGITS | kind::ADDRESS,
        'а'..='я' | 'ё' => kind::SMALL_RUSSIAN,
        'А'..='Я' | 'Ё' => kind::LARGE_RUSSIAN,
        'a'..='z' => kind::SMALL | kind::ADDRESS,
        'A'..='Z' => kind::LARGE | kind::ADDRESS,
        _ if letter.is_ascii() => kind::SIGNS | kind::ADDRESS,
        _ => kind::OTHERS,
    }
}

/// The key at a place, if the program wants it.
fn key(page: u32, place: usize, kinds: u32) -> Option<char> {
    let rows = PAGES.get(page as usize)?;
    let letter = rows.get(place / COLUMNS)?.chars().nth(place % COLUMNS)?;
    (class(letter) & kinds != 0).then_some(letter)
}

/// The first place with a key on a page, letters first.
fn first_key(page: u32, kinds: u32) -> Option<usize> {
    let places = (FIRST_LETTER..COLUMNS * ROWS).chain(0..FIRST_LETTER);
    let mut places = places.filter(|&place| key(page, place, kinds).is_some());
    places.next()
}

/// The next page that has keys.
fn next_page(page: u32, kinds: u32) -> u32 {
    let count = PAGES.len() as u32;
    let mut pages = (1..=count).map(|by| (page % count + by) % count);
    let next = pages.find(|&page| {
        // Digits alone are on the first page, too.
        let letters = FIRST_LETTER..COLUMNS * ROWS;
        letters
            .clone()
            .any(|place| key(page, place, kinds).is_some())
    });
    next.unwrap_or(0)
}

impl Console {
    fn keyboard_request(&self) -> Request {
        let parameters = self.kernel.keyboard.parameters;
        let at = self.read_word(parameters.wrapping_add(52));
        let word = |i: u32| self.read_word(at.wrapping_add(4 * i));
        let kinds = word(4) & kind::KNOWN;
        let limit = match word(12) {
            0 => u32::MAX,
            limit => limit,
        };
        let room = word(9).saturating_sub(1);
        Request {
            at,
            // There are no Japanese and Korean letters. Others are better than none.
            kinds: if kinds == 0 {
                kind::KNOWN | kind::OTHERS
            } else {
                kinds
            },
            question: word(7),
            text: word(8),
            most: limit.min(room).min(MOST_LETTERS as u32 - 1) as usize,
        }
    }

    /// The letters of a text, two bytes each, up to a zero.
    fn read_wide(&self, at: u32, most: usize) -> Vec<u16> {
        if at == 0 {
            return Vec::new();
        }
        let letters = (0..most as u32).map(|i| at.wrapping_add(2 * i));
        let letters = letters.map(|at| self.read_word(at & !3) >> (8 * (at & 2)));
        let letters = letters.map(|letter| letter as u16);
        letters.take_while(|&letter| letter != 0).collect()
    }

    fn typed(&self) -> &[u16] {
        let letters = &self.kernel.typed;
        let end = letters.iter().position(|&letter| letter == 0);
        &letters[..end.unwrap_or(MOST_LETTERS)]
    }

    fn type_letter(&mut self, letter: char, most: usize) {
        let count = self.typed().len();
        let mut units = [0; 2];
        if let ([unit], true) = (&*letter.encode_utf16(&mut units), count < most) {
            self.kernel.typed[count] = *unit;
        }
    }

    fn close_keyboard(&mut self, result: u32) {
        let dialog = &mut self.kernel.keyboard;
        dialog.values[value::RESULT] = result;
        dialog.closes_after(MESSAGE_CLOSES);
    }

    fn finish_keyboard(&mut self) {
        let request = self.keyboard_request();
        let result = self.kernel.keyboard.values[value::RESULT];
        self.kernel.keyboard.status = step::IS_DONE;
        self.write_word(self.kernel.keyboard.parameters.wrapping_add(28), 0);
        self.write_word(request.at.wrapping_add(44), result);
        let to = self.read_word(request.at.wrapping_add(40));
        let has_room = self.read_word(request.at.wrapping_add(36)) > 0;
        if result == answer::CHANGED && to != 0 && has_room {
            // The program may have changed how much it wants in between.
            let letters = self.typed().iter().take(request.most).chain(&[0]);
            let bytes: Vec<u8> = letters.flat_map(|letter| letter.to_le_bytes()).collect();
            self.write_bytes(to, &bytes);
        }
    }

    pub fn show_keyboard(&self, overlay: &mut Overlay<'_>) {
        const LEFT: usize = 60;
        const TOP: usize = 116;
        const KEY: [usize; 2] = [30, 24];
        let dialog = &self.kernel.keyboard;
        let request = self.keyboard_request();
        overlay.darken(0, HIGH);
        let question = String::from_utf16_lossy(&self.read_wide(request.question, 128));
        overlay.text(LEFT, 16, WIDE - 2 * LEFT, LIGHT, &question);
        let text = self.typed();
        // The end of a long one.
        let start = text.len().saturating_sub(28);
        let shown = String::from_utf16_lossy(&text[start..]) + "_";
        overlay.bar(48, LINE_HIGH + 8);
        overlay.text(LEFT, 52, WIDE - 2 * LEFT, WHITE, &shown);
        let count = format!("{}/{}", text.len(), request.most);
        overlay.text(LEFT, 80, 100, DARK, &count);
        for place in 0..COLUMNS * ROWS {
            let left = LEFT + place % COLUMNS * KEY[0];
            let top = TOP + place / COLUMNS * KEY[1];
            let is_chosen = place == dialog.chosen as usize;
            if is_chosen {
                overlay.field(left, top, KEY[0], KEY[1]);
            }
            if let Some(letter) = key(dialog.values[value::PAGE], place, request.kinds) {
                let color = if is_chosen { WHITE } else { LIGHT };
                overlay.text(left + 10, top + 3, KEY[0], color, &letter.to_string());
            }
        }
        let accepts = cross_accepts(self, dialog.parameters);
        let (accept, back) = if accepts {
            ("Cross", "Circle")
        } else {
            ("Circle", "Cross")
        };
        overlay.line(
            1,
            &format!("{accept}: Type    {back}: Delete    Square: Space    Select: Other keys"),
        );
        overlay.line(0, "Start: Done    Triangle: Cancel");
    }
}

pub fn start_keyboard(c: &mut Console) -> u32 {
    if c.read_word(c.a(0)) != SIZE {
        return errors::ILLEGAL_DIALOG;
    }
    if let Err(error) = start(c, keyboard) {
        return error;
    }
    let request = c.keyboard_request();
    let text = c.read_wide(request.text, request.most);
    c.kernel.typed = [0; MOST_LETTERS];
    c.kernel.typed[..text.len()].copy_from_slice(&text);
    let page = next_page(PAGES.len() as u32 - 1, request.kinds);
    c.kernel.keyboard.values[value::PAGE] = page;
    c.kernel.keyboard.chosen = first_key(page, request.kinds).unwrap_or(0) as u32;
    0
}

pub fn keyboard_state(c: &mut Console) -> u32 {
    ask(c, keyboard)
}

pub fn end_keyboard(c: &mut Console) -> u32 {
    end(c, keyboard)
}

pub fn update_keyboard(c: &mut Console) -> u32 {
    let dialog = match latest(c, keyboard) {
        Ok(dialog) if dialog.status == step::RUNS => dialog,
        other => return other.err().unwrap_or(0),
    };
    if dialog.is_closing() {
        if dialog.is_closed_now() {
            c.finish_keyboard();
        }
        return 0;
    }
    let pad = c.kernel.pad[0];
    let new = pad & !c.kernel.keyboard.pressed;
    c.kernel.keyboard.pressed = pad;
    let request = c.keyboard_request();
    let accepts = cross_accepts(c, c.kernel.keyboard.parameters);
    let (accept, back) = if accepts {
        (button::CROSS, button::CIRCLE)
    } else {
        (button::CIRCLE, button::CROSS)
    };
    let dialog = &mut c.kernel.keyboard;
    let page = dialog.values[value::PAGE];
    let (row, column) = {
        let place = dialog.chosen as usize % (COLUMNS * ROWS);
        (place / COLUMNS, place % COLUMNS)
    };
    let is_new = |button: u32| new & button != 0;
    // One thing at a time, the most important one first.
    if is_new(START) {
        c.close_keyboard(answer::CHANGED);
    } else if is_new(TRIANGLE) {
        c.close_keyboard(answer::CANCELLED);
    } else if is_new(accept) {
        if let Some(letter) = key(page, row * COLUMNS + column, request.kinds) {
            c.type_letter(letter, request.most);
        }
    } else if is_new(back) {
        let count = c.typed().len();
        if count > 0 {
            c.kernel.typed[count - 1] = 0;
        }
    } else if is_new(SQUARE) {
        c.type_letter(' ', request.most);
    } else if is_new(SELECT) {
        dialog.values[value::PAGE] = next_page(page, request.kinds);
    } else {
        let (row, column) = if is_new(button::UP) {
            ((row + ROWS - 1) % ROWS, column)
        } else if is_new(button::DOWN) {
            ((row + 1) % ROWS, column)
        } else if is_new(button::LEFT) {
            (row, (column + COLUMNS - 1) % COLUMNS)
        } else if is_new(button::RIGHT) {
            (row, (column + 1) % COLUMNS)
        } else {
            return 0;
        };
        dialog.chosen = (row * COLUMNS + column) as u32;
    }
    0
}

// What is not there. The player reads that, and the program learns that the player has gone
// back.

/// As a program gets it from PPSSPP when the player leaves the network dialog.
const LEFT_BY_PLAYER: u32 = 2;

fn missing(kernel: &mut Kernel) -> &mut Dialog {
    &mut kernel.missing
}

pub fn start_missing(c: &mut Console) -> u32 {
    start(c, missing).err().unwrap_or(0)
}

pub fn missing_state(c: &mut Console) -> u32 {
    ask(c, missing)
}

pub fn end_missing(c: &mut Console) -> u32 {
    end(c, missing)
}

pub fn update_missing(c: &mut Console) -> u32 {
    let dialog = match latest(c, missing) {
        Ok(dialog) if dialog.status == step::RUNS => dialog,
        other => return other.err().unwrap_or(0),
    };
    if dialog.is_closing() {
        if dialog.is_closed_now() {
            dialog.status = step::IS_DONE;
            let parameters = dialog.parameters;
            c.write_word(parameters.wrapping_add(28), LEFT_BY_PLAYER);
        }
        return 0;
    }
    let pad = c.kernel.pad[0];
    let dialog = &mut c.kernel.missing;
    let new = pad & !dialog.pressed;
    dialog.pressed = pad;
    // There is only one way to go.
    if new & (button::CROSS | button::CIRCLE) != 0 {
        dialog.closes_after(MESSAGE_CLOSES);
    }
    0
}

/// The console was never connected to anything.
pub fn check_connection(_: &mut Console) -> u32 {
    errors::NO_CONNECTION
}
