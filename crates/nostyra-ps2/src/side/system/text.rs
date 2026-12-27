//! The library for text and stretches of memory, functions of the C language.

use super::Side;
use crate::side::cpu::{Cpu, GP, RA, SP, V0};

/// No text is longer than this.
const LONGEST: u32 = 0x1_0000;

const UPPER: u8 = 1;
const LOWER: u8 = 2;
const DIGIT: u8 = 4;
const SPACE: u8 = 8;
const PUNCTUATION: u8 = 0x10;
const CONTROL: u8 = 0x20;
const HEX: u8 = 0x40;

/// What a letter is, as programs ask for it.
fn kind(letter: u8) -> u8 {
    let hex = if letter.is_ascii_hexdigit() && !letter.is_ascii_digit() {
        HEX
    } else {
        0
    };
    hex | match letter {
        b'A'..=b'Z' => UPPER,
        b'a'..=b'z' => LOWER,
        b'0'..=b'9' => DIGIT,
        b' ' => SPACE | 0x80,
        9..=13 => SPACE | CONTROL,
        0..=31 | 127 => CONTROL,
        33..=126 => PUNCTUATION,
        _ => 0,
    }
}

/// Where a program keeps its place to jump back to: registers 16 to 23 and some more.
const KEPT: [usize; 12] = [RA, SP, 30, 16, 17, 18, 19, 20, 21, 22, 23, GP];

impl Side {
    fn length(&mut self, at: u32) -> u32 {
        (0..LONGEST)
            .find(|i| self.read8(at.wrapping_add(*i)) == 0)
            .unwrap_or(LONGEST)
    }

    fn letters(&mut self, at: u32) -> Vec<u8> {
        (0..LONGEST)
            .map(|i| self.read8(at.wrapping_add(i)))
            .take_while(|b| *b != 0)
            .collect()
    }

    fn copy(&mut self, to: u32, from: u32, count: u32) {
        let count = count.min(crate::side::MEMORY as u32);
        self.used += count / 4;
        let data = self.stretch(from, count).to_vec();
        self.put(to, &data);
    }

    fn fill(&mut self, to: u32, value: u8, count: u32) {
        let count = count.min(crate::side::MEMORY as u32);
        self.used += count / 4;
        self.put(to, &vec![value; count as usize]);
    }

    /// The difference of the first bytes that are not equal; `text` ends at a zero.
    fn compare(&mut self, a: u32, b: u32, count: u32, text: bool) -> u32 {
        for i in 0..count.min(LONGEST) {
            let (x, y) = (self.read8(a.wrapping_add(i)), self.read8(b.wrapping_add(i)));
            if x != y {
                return u32::from(x).wrapping_sub(y.into());
            }
            if text && x == 0 {
                break;
            }
        }
        0
    }

    pub(crate) fn text_call(&mut self, function: u32, about: [u32; 4]) -> Option<u32> {
        let [a, b, c, d] = about;
        let found = |place: Option<usize>| place.map_or(0, |i| a.wrapping_add(i as u32));
        Some(match function {
            4 => {
                let kept = KEPT.map(|i| self.cpu.r[i]);
                self.give_all(a, &kept);
                0
            }
            5 => {
                let mut cpu: Cpu = self.cpu.clone();
                for (i, register) in KEPT.iter().enumerate() {
                    cpu.r[*register] = self.read32(a.wrapping_add(i as u32 * 4));
                }
                cpu.pc = cpu.r[RA];
                cpu.r[V0] = b;
                self.cpu = cpu;
                return None;
            }
            6 => u32::from((a as u8).to_ascii_uppercase()),
            7 => u32::from((a as u8).to_ascii_lowercase()),
            8 => u32::from(kind(a as u8)),
            10 => {
                let data = self.stretch(a, c).to_vec();
                found(data.iter().position(|x| *x == b as u8))
            }
            11 | 15 => self.compare(a, b, c, false),
            12 | 13 | 40 => {
                self.copy(a, b, c);
                a
            }
            14 | 41 => {
                self.fill(a, b as u8, c);
                a
            }
            16 => {
                self.copy(b, a, c);
                0
            }
            17 => {
                self.fill(a, 0, b);
                0
            }
            18 => {
                // A function takes every letter here; none was seen to need it.
                self.note(|| "prnt is not there yet".into());
                0
            }
            19 => self.print_to(a, 1),
            20 => {
                let end = self.length(a);
                let mut text = self.letters(b);
                text.push(0);
                self.put(a.wrapping_add(end), &text);
                a
            }
            21 | 25 => {
                let mut text = self.letters(a);
                text.push(0);
                found(text.iter().position(|x| *x == b as u8))
            }
            22 => self.compare(a, b, LONGEST, true),
            23 => {
                let mut text = self.letters(b);
                text.push(0);
                self.put(a, &text);
                a
            }
            24 | 31 | 33 => {
                let (text, set) = (self.letters(a), self.letters(b));
                let stop = text
                    .iter()
                    .position(|x| set.contains(x) == (function != 33));
                match function {
                    31 => found(stop),
                    _ => stop.unwrap_or(text.len()) as u32,
                }
            }
            26 | 32 => {
                let mut text = self.letters(a);
                text.push(0);
                found(text.iter().rposition(|x| *x == b as u8))
            }
            27 => self.length(a),
            28 => {
                let end = self.length(a);
                let mut text = self.letters(b);
                text.truncate(c as usize);
                text.push(0);
                self.put(a.wrapping_add(end), &text);
                a
            }
            29 => self.compare(a, b, c, true),
            30 => {
                let mut text = self.letters(b);
                text.resize(c.min(LONGEST) as usize, 0);
                self.put(a, &text);
                a
            }
            34 => {
                let (text, part) = (self.letters(a), self.letters(b));
                if part.is_empty() {
                    a
                } else {
                    found(text.windows(part.len()).position(|x| x == part))
                }
            }
            35 | 43 => {
                // The place to go on is the program's, or one of the system's.
                let keeps = if function == 43 { c } else { super::BACK - 4 };
                let from = if a != 0 { a } else { self.read32(keeps) };
                self.next_word(from, b, keeps)
            }
            36 | 38 => self.number(a, b, c),
            37 => {
                let value = self.number(a, 0, 10);
                self.give(b, value);
                a
            }
            42 => self.print_list(a, b, c),
            _ => {
                self.note(|| format!("text function {function}: {a:X} {b:X} {c:X} {d:X}"));
                0
            }
        })
    }

    fn next_word(&mut self, from: u32, marks: u32, keeps: u32) -> u32 {
        if from == 0 {
            return 0;
        }
        let (text, marks) = (self.letters(from), self.letters(marks));
        let Some(begin) = text.iter().position(|x| !marks.contains(x)) else {
            self.write32(keeps, 0);
            return 0;
        };
        let end = text[begin..].iter().position(|x| marks.contains(x));
        match end {
            Some(length) => {
                let end = from.wrapping_add((begin + length) as u32);
                self.write8(end, 0);
                self.write32(keeps, end.wrapping_add(1));
            }
            None => self.write32(keeps, 0),
        }
        from.wrapping_add(begin as u32)
    }

    /// Reads a number; writes where it ends.
    fn number(&mut self, at: u32, end: u32, base: u32) -> u32 {
        let text = self.letters(at);
        let mut i = text.iter().take_while(|b| b.is_ascii_whitespace()).count();
        let negative = text.get(i) == Some(&b'-');
        if matches!(text.get(i), Some(b'-' | b'+')) {
            i += 1;
        }
        let hex = text[i.min(text.len())..].starts_with(b"0x")
            || text[i.min(text.len())..].starts_with(b"0X");
        let mut base = base;
        if hex && matches!(base, 0 | 16) {
            (base, i) = (16, i + 2);
        } else if base == 0 {
            base = if text.get(i) == Some(&b'0') { 8 } else { 10 };
        }
        let mut value = 0u32;
        while let Some(digit) = text
            .get(i)
            .and_then(|b| char::from(*b).to_digit(base.clamp(2, 36)))
        {
            value = value.wrapping_mul(base).wrapping_add(digit);
            i += 1;
        }
        self.give(end, at.wrapping_add(i as u32));
        if negative {
            value.wrapping_neg()
        } else {
            value
        }
    }
}
