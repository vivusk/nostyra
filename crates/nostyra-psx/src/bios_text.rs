//! Memory, string, number and printing functions of the built-in BIOS, with the bugs that
//! the documentation knows of.

use crate::bios::{place, reg, PRINT_TIME};
use crate::console::Console;
use crate::memory::RAM;

/// No string is followed further than this.
const LONGEST: u32 = RAM as u32;

fn is_blank(byte: u8) -> bool {
    matches!(byte, 9..=13 | 32)
}

/// The longest that `printf` takes, in processor cycles.
const LONGEST_PRINT: u64 = 1 << 22;
/// The most characters that a width asks for.
const WIDEST: i32 = 1000;
/// What it takes to look at a character.
const LOOK_TIME: u64 = 4;

impl Console {
    fn length_of(&mut self, text: u32) -> u32 {
        let length = (0..LONGEST)
            .find(|&i| self.peek8(text.wrapping_add(i)) == 0)
            .unwrap_or(LONGEST);
        self.look_at(length);
        length
    }

    /// Lets the time pass that it takes to go through characters.
    fn look_at(&mut self, count: u32) {
        self.clock += u64::from(count) * LOOK_TIME;
    }

    pub(crate) fn text(&mut self, address: u32) -> Vec<u8> {
        (0..self.length_of(address))
            .map(|i| self.peek8(address.wrapping_add(i)))
            .collect()
    }

    fn copy(&mut self, target: u32, source: u32, length: u32) {
        for i in 0..length {
            let byte = self.peek8(source.wrapping_add(i));
            self.poke8(target.wrapping_add(i), byte);
        }
        self.clock += u64::from(length) * 4;
    }

    fn byte(&self, address: u32, offset: u32) -> u8 {
        self.peek8(address.wrapping_add(offset))
    }

    /// Which characters a text has. The end does not count.
    fn characters(&mut self, list: u32) -> [bool; 256] {
        let mut found = [false; 256];
        for i in 0..self.length_of(list) {
            found[usize::from(self.byte(list, i))] = true;
        }
        found
    }

    /// The place of the first or last of `length` characters that is `wanted`, or 0.
    fn find_byte(&mut self, text: u32, length: u32, wanted: u8, from_end: bool) -> u32 {
        let mut found = (0..length).filter(|&i| self.byte(text, i) == wanted);
        let found = if from_end {
            found.next_back()
        } else {
            found.next()
        };
        self.look_at(match found {
            Some(i) if from_end => length - i,
            Some(i) => i,
            None => length,
        });
        found.map_or(0, |i| text.wrapping_add(i))
    }

    pub(crate) fn text_function(&mut self, number: u32) {
        let (a, b, c) = (self.arg(0), self.arg(1), self.arg(2));
        let valid_length = c <= 0x7FFF_FFFF;
        let c = c.min(LONGEST);
        let result = match number {
            0x0A => digit(a as u8).unwrap_or(9_999_999),
            0x0C | 0x0D => {
                if a == 0 {
                    return self.give(0);
                }
                let (value, end) = self.number(a, c, number == 0x0D, b'o');
                self.poke32(b, end);
                value
            }
            0x0E | 0x0F => (a as i32).unsigned_abs(),
            0x10 | 0x11 => self.number(a, 10, true, b'0').0,
            0x12 => {
                let (value, end) = self.number(a, 10, true, b'o');
                self.poke32(b, value);
                end
            }
            0x13 => {
                self.save_place(a);
                0
            }
            0x14 => {
                self.jump_far(a);
                b
            }
            0x15 | 0x16 => {
                if a == 0 || b == 0 {
                    return self.give(0);
                }
                let mut length = self.length_of(b);
                if number == 0x16 {
                    length = length.min(c);
                }
                let end = a.wrapping_add(self.length_of(a));
                self.copy(end, b, length);
                self.poke8(end.wrapping_add(length), 0);
                a
            }
            0x17 | 0x18 => {
                let most = if number == 0x17 { LONGEST } else { c };
                self.compare_texts(a, b, most)
            }
            0x19 => {
                if a == 0 || b == 0 {
                    return self.give(0);
                }
                let length = self.length_of(b);
                self.copy(a, b, length + 1);
                a
            }
            0x1A => {
                if a == 0 || b == 0 {
                    return self.give(0);
                }
                let length = self.length_of(b).min(c);
                self.copy(a, b, length);
                self.fill(a.wrapping_add(length), 0, c - length);
                a
            }
            0x1B if a == 0 => 0,
            0x1B => self.length_of(a),
            0x1C..=0x1F => {
                let length = if a == 0 { 0 } else { self.length_of(a) + 1 };
                self.find_byte(a, length, b as u8, number & 1 != 0)
            }
            0x20 => {
                let (length, list) = (self.length_of(a), self.characters(b));
                match (0..length).find(|&i| list[usize::from(self.byte(a, i))]) {
                    Some(i) => a.wrapping_add(i),
                    None if length == 0 => 0,
                    None => a,
                }
            }
            0x21 | 0x22 => {
                let wanted = number == 0x22;
                let (length, list) = (self.length_of(a), self.characters(b));
                (0..length)
                    .find(|&i| list[usize::from(self.byte(a, i))] == wanted)
                    .unwrap_or(length)
            }
            0x23 => self.next_token(a, b),
            0x24 => self.find_text(a, b),
            0x25 => u32::from((a as u8).to_ascii_uppercase()),
            0x26 => u32::from((a as u8).to_ascii_lowercase()),
            0x27 | 0x2A => {
                let (target, source) = if number == 0x27 { (b, a) } else { (a, b) };
                if a != 0 && valid_length {
                    self.copy(target, source, c);
                }
                a
            }
            0x28 | 0x2B => {
                let (byte, length, valid) = if number == 0x28 {
                    (0, b.min(LONGEST), b <= 0x7FFF_FFFF)
                } else {
                    (b as u8, c, valid_length)
                };
                if a == 0 || length == 0 || !valid {
                    return self.give(0);
                }
                self.fill(a, byte, length);
                a
            }
            0x2C => {
                if a != 0 && valid_length {
                    if a >= b.wrapping_add(c) && b < a {
                        // One byte too many, from the end.
                        for i in (0..=c).rev() {
                            let byte = self.byte(b, i);
                            self.poke8(a.wrapping_add(i), byte);
                        }
                        self.clock += u64::from(c) * 4;
                    } else {
                        self.copy(a, b, c);
                    }
                }
                a
            }
            0x29 | 0x2D => {
                if a == 0 || b == 0 {
                    return self.give(0);
                }
                // The difference is that of the bytes behind the ones that differ.
                let differs = (0..c).find(|&i| self.byte(a, i) != self.byte(b, i));
                self.look_at(differs.unwrap_or(c));
                differs.map_or(0, |i| {
                    u32::from(self.byte(a, i + 1)).wrapping_sub(self.byte(b, i + 1).into())
                })
            }
            0x2E => {
                let length = if a != 0 && valid_length { c } else { 0 };
                self.find_byte(a, length, b as u8, false)
            }
            0x2F => {
                let next = self
                    .peek32(place::RANDOM)
                    .wrapping_mul(0x41C6_4E6D)
                    .wrapping_add(12345);
                self.poke32(place::RANDOM, next);
                next >> 16 & 0x7FFF
            }
            0x30 => {
                self.poke32(place::RANDOM, a);
                return;
            }
            // Floating point: the original stops here, for want of a processor for it.
            _ => 0,
        };
        self.give(result);
    }

    fn save_place(&mut self, buffer: u32) {
        let r = self.cpu.r;
        self.poke32(buffer, r[reg::RA]);
        self.poke32(buffer.wrapping_add(4), r[reg::SP]);
        self.poke32(buffer.wrapping_add(8), r[reg::FP]);
        for i in 0..8 {
            self.poke32(buffer.wrapping_add(0xC + 4 * i), r[reg::S0 + i as usize]);
        }
        self.poke32(buffer.wrapping_add(0x2C), r[reg::GP]);
    }

    fn compare_texts(&mut self, a: u32, b: u32, most: u32) -> u32 {
        match (a, b) {
            (0, 0) => return 0,
            (0, _) => return u32::MAX,
            (_, 0) => return 1,
            _ => {}
        }
        for i in 0..most {
            let (x, y) = (self.byte(a, i), self.byte(b, i));
            self.look_at(1);
            if x != y {
                return (i32::from(x as i8) - i32::from(y as i8)) as u32;
            }
            if x == 0 {
                break;
            }
        }
        0
    }

    fn next_token(&mut self, text: u32, list: u32) -> u32 {
        if text != 0 {
            let length = self.length_of(text).min(255);
            self.copy(place::TOKEN_BUFFER, text, length);
            self.poke8(place::TOKEN_BUFFER + length, 0);
            self.poke32(place::TOKEN, place::TOKEN_BUFFER);
        }
        let start = self.peek32(place::TOKEN);
        if start == 0 || self.peek8(start) == 0 {
            return 0;
        }
        let length = self.length_of(start);
        let marks = self.characters(list);
        let end = (0..length)
            .find(|&i| marks[usize::from(self.byte(start, i))])
            .unwrap_or(length);
        let mut next = start.wrapping_add(end);
        if end < length {
            self.poke8(next, 0);
            next = next.wrapping_add(1);
            // Only a list of one character skips more of the same.
            if self.length_of(list) == 1 {
                while marks[usize::from(self.peek8(next))] {
                    next = next.wrapping_add(1);
                }
            }
        }
        self.poke32(place::TOKEN, next);
        start
    }

    /// Does not go back after a match that breaks off, just like the original.
    fn find_text(&mut self, text: u32, wanted: u32) -> u32 {
        let mut at = text;
        for _ in 0..LONGEST {
            if self.peek8(at) == 0 {
                break;
            }
            let mut i = 0;
            while self.byte(wanted, i) != 0 && self.byte(at, i) == self.byte(wanted, i) {
                i += 1;
            }
            self.look_at(i + 1);
            if self.byte(wanted, i) == 0 {
                return at;
            }
            at = at.wrapping_add(i.max(1));
        }
        0
    }

    /// Reads a number and returns it with the address behind it. `octal` is the letter that
    /// stands in front of octal numbers.
    fn number(&mut self, text: u32, base: u32, signed: bool, octal: u8) -> (u32, u32) {
        let mut at = text;
        for _ in 0..LONGEST {
            if !is_blank(self.peek8(at)) {
                break;
            }
            at = at.wrapping_add(1);
        }
        let is_negative = signed && self.peek8(at) == b'-';
        if is_negative {
            at = at.wrapping_add(1);
        }
        let mut base = if (2..=36).contains(&base) { base } else { 10 };
        let first = self.peek8(at).to_ascii_lowercase();
        let second = self.byte(at, 1).to_ascii_lowercase();
        if first == b'0' && matches!(second, b'x' | b'b') {
            base = if second == b'x' { 16 } else { 2 };
            at = at.wrapping_add(2);
        } else if first == octal {
            base = 8;
            at = at.wrapping_add(1);
        }
        self.look_at(at.wrapping_sub(text));
        let start = at;
        let mut value = 0u32;
        for _ in 0..LONGEST {
            match digit(self.peek8(at)) {
                Some(digit) if digit < base => {
                    value = value.wrapping_mul(base).wrapping_add(digit);
                }
                _ => break,
            }
            at = at.wrapping_add(1);
        }
        self.look_at(at.wrapping_sub(start));
        (
            if is_negative {
                value.wrapping_neg()
            } else {
                value
            },
            at,
        )
    }

    /// From now on, keeps what the program prints.
    pub fn keep_printed_text(&mut self) {
        self.printed = Some(Vec::new());
    }

    /// What the program printed since the last call.
    pub fn printed_text(&mut self) -> String {
        let text = self.printed.as_mut().map(std::mem::take);
        String::from_utf8_lossy(&text.unwrap_or_default()).into_owned()
    }

    /// Where the program and the drive are, for the examples.
    pub fn describe(&self) -> String {
        format!(
            "pc {:08x} (after {:08x}) ra {:08x}, interrupts {:03x} of {:03x}, status {:08x}, drive {:02x} at {}",
            self.cpu.pc,
            self.cpu.cop0[14],
            self.cpu.r[31],
            self.interrupts.status,
            self.interrupts.mask,
            self.cpu.status(),
            self.cdrom.status(),
            self.cdrom.passed,
        )
    }

    pub(crate) fn print_byte(&mut self, byte: u8) {
        if let Some(printed) = &mut self.printed {
            printed.push(byte);
        }
    }

    fn print_bytes(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&byte| self.print_byte(byte));
        self.clock += bytes.len() as u64 * PRINT_TIME;
    }

    /// `printf`.
    pub(crate) fn print_formatted(&mut self) {
        let start = self.clock;
        let mut at = self.arg(0);
        let mut used = 1;
        let mut next = |console: &Self| {
            let value = console.arg(used);
            used += 1;
            value
        };
        for _ in 0..LONGEST {
            // A damaged format could go on for a very long time.
            if self.clock - start > LONGEST_PRINT {
                break;
            }
            let byte = self.peek8(at);
            at = at.wrapping_add(1);
            match byte {
                0 => break,
                b'%' => {}
                _ => {
                    self.print_bytes(&[byte]);
                    continue;
                }
            }
            let (mut left, mut zeros, mut sign, mut alternate) = (false, false, None, false);
            let mut width = 0i32;
            let mut code;
            // Flags may also stand behind the width.
            for i in 0.. {
                code = self.peek8(at);
                match code {
                    b'-' => left = true,
                    b'0' if width == 0 => zeros = true,
                    b'0'..=b'9' => width = width * 10 + i32::from(code - b'0'),
                    b'*' => width = next(self) as i32,
                    b'+' | b' ' => sign = Some(code),
                    b'#' => alternate = true,
                    _ => break,
                }
                width = width.clamp(-WIDEST, WIDEST);
                if i > 100 {
                    break;
                }
                at = at.wrapping_add(1);
            }
            if width < 0 {
                left = true;
                width = -width;
            }
            let mut most = None;
            if self.peek8(at) == b'.' {
                at = at.wrapping_add(1);
                let mut size = 0i32;
                if self.peek8(at) == b'*' {
                    at = at.wrapping_add(1);
                    size = next(self) as i32;
                }
                while let digit @ b'0'..=b'9' = self.peek8(at) {
                    size = (size.clamp(0, 1000) * 10 + i32::from(digit - b'0')).min(1000);
                    at = at.wrapping_add(1);
                }
                most = Some(size.clamp(0, 1000) as usize);
            }
            let mut half = false;
            while let kind @ (b'h' | b'l' | b'L') = self.peek8(at) {
                half = kind == b'h';
                at = at.wrapping_add(1);
            }
            code = self.peek8(at);
            if code == 0 {
                break;
            }
            at = at.wrapping_add(1);

            let mut prefix = Vec::new();
            let body = match code {
                b'c' => vec![next(self) as u8],
                b's' => {
                    let text = next(self);
                    let mut text = if text == 0 {
                        b"<NULL>".to_vec()
                    } else {
                        self.text(text)
                    };
                    text.truncate(most.unwrap_or(usize::MAX));
                    text
                }
                b'n' => {
                    let _ = next(self);
                    continue;
                }
                b'i' | b'd' | b'D' | b'u' | b'U' | b'o' | b'O' | b'x' | b'X' | b'p' => {
                    let mut value = next(self);
                    if half {
                        value = value as i16 as u32;
                    }
                    if matches!(code, b'i' | b'd' | b'D') {
                        if (value as i32) < 0 {
                            prefix.push(b'-');
                            value = value.wrapping_neg();
                        } else {
                            prefix.extend(sign);
                        }
                    }
                    let mut digits = match code {
                        b'o' | b'O' => format!("{value:o}"),
                        b'x' | b'p' => format!("{value:x}"),
                        b'X' => format!("{value:X}"),
                        _ => value.to_string(),
                    }
                    .into_bytes();
                    if alternate && matches!(code, b'x' | b'X') {
                        prefix.extend([b'0', code]);
                    }
                    let least = match most {
                        Some(most) => most,
                        None if zeros && !left => (width as usize).saturating_sub(prefix.len()),
                        None => 0,
                    };
                    while digits.len() < least.min(1000) {
                        digits.insert(0, b'0');
                    }
                    digits
                }
                _ => vec![code],
            };
            let padding = (width as usize).saturating_sub(prefix.len() + body.len());
            let padding = vec![b' '; padding];
            let parts = if left {
                [prefix, body, padding]
            } else {
                [padding, prefix, body]
            };
            for part in parts {
                self.print_bytes(&part);
            }
        }
    }
}

fn digit(byte: u8) -> Option<u32> {
    char::from(byte).to_digit(36)
}
