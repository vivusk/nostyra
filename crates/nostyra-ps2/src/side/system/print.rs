//! Text with numbers put in, as `printf` makes it.

use super::Side;

impl Side {
    /// Prints a message; `first` is the argument with the text.
    pub(crate) fn print_call(&mut self, first: u32) -> u32 {
        let format = self.argument(first);
        let text = self.formatted(format, &mut |side, i| side.argument(first + 1 + i));
        self.said.extend_from_slice(&text);
        text.len() as u32
    }

    /// Puts the text into memory.
    pub(crate) fn print_to(&mut self, to: u32, first: u32) -> u32 {
        let format = self.argument(first);
        let text = self.formatted(format, &mut |side, i| side.argument(first + 1 + i));
        self.put_text(to, text)
    }

    /// The same with the numbers in a list.
    pub(crate) fn print_list(&mut self, to: u32, format: u32, list: u32) -> u32 {
        let text = self.formatted(format, &mut |side, i| side.read32(list.wrapping_add(i * 4)));
        self.put_text(to, text)
    }

    fn put_text(&mut self, to: u32, mut text: Vec<u8>) -> u32 {
        let length = text.len() as u32;
        text.push(0);
        self.put(to, &text);
        length
    }

    fn formatted(&mut self, format: u32, next: &mut dyn FnMut(&mut Self, u32) -> u32) -> Vec<u8> {
        let format = self.text(format).into_bytes();
        let mut out = Vec::new();
        let mut used = 0;
        let mut argument = |side: &mut Self| {
            used += 1;
            next(side, used - 1)
        };
        let mut letters = format.iter().copied().peekable();
        while let Some(letter) = letters.next() {
            if letter != b'%' {
                out.push(letter);
                continue;
            }
            let (mut left, mut zeros, mut plus) = (false, false, false);
            while let Some(flag) = letters.next_if(|b| b"-0+ #".contains(b)) {
                left |= flag == b'-';
                zeros |= flag == b'0';
                plus |= flag == b'+';
            }
            let mut size = [0usize, usize::MAX];
            for (i, size) in size.iter_mut().enumerate() {
                if i == 1 {
                    if letters.next_if_eq(&b'.').is_none() {
                        break;
                    }
                    *size = 0;
                }
                if letters.next_if_eq(&b'*').is_some() {
                    *size = argument(self) as usize;
                }
                while let Some(digit) = letters.next_if(u8::is_ascii_digit) {
                    *size = size
                        .saturating_mul(10)
                        .saturating_add((digit - b'0').into());
                }
                *size = (*size).min(4096);
            }
            let [width, precision] = size;
            while letters.next_if(|b| b"lhzL".contains(b)).is_some() {}
            let Some(kind) = letters.next() else {
                break;
            };
            let mut text = match kind {
                b'd' | b'i' => {
                    let value = argument(self) as i32;
                    let sign = if plus && value >= 0 { "+" } else { "" };
                    format!("{sign}{value}").into_bytes()
                }
                b'u' => argument(self).to_string().into_bytes(),
                b'x' | b'p' => format!("{:x}", argument(self)).into_bytes(),
                b'X' => format!("{:X}", argument(self)).into_bytes(),
                b'o' => format!("{:o}", argument(self)).into_bytes(),
                b'c' => vec![argument(self) as u8],
                b's' => {
                    let at = argument(self);
                    let mut text = self.text(at).into_bytes();
                    text.truncate(precision);
                    text
                }
                other => vec![other],
            };
            if b"diuxXop".contains(&kind) && precision != usize::MAX {
                let missing = precision.min(64).saturating_sub(text.len());
                text.splice(0..0, vec![b'0'; missing]);
            }
            let missing = width.saturating_sub(text.len());
            if left {
                text.resize(text.len() + missing, b' ');
            } else {
                let filler = if zeros && kind != b's' { b'0' } else { b' ' };
                // Zeros go behind a sign.
                let signed = filler == b'0' && matches!(text.first(), Some(b'-' | b'+'));
                let place = usize::from(signed);
                text.splice(place..place, vec![filler; missing]);
            }
            out.extend(text);
        }
        out
    }
}
