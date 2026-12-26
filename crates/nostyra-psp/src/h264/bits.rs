//! Numbers in the heads of a stream, one bit after the other (7.2, 9.1).

use super::Trouble;

/// The bytes of a unit without those that only keep it from looking like the start of another
/// one (7.3.1).
pub fn without_guards(unit: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(unit.len());
    let mut zeros = 0;
    for &byte in unit {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        bytes.push(byte);
    }
    bytes
}

/// The units of a stream, each without its start code (annex B).
pub fn units(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = after_start(stream);
    std::iter::from_fn(move || {
        let unit = rest?;
        let end = unit.windows(3).position(|bytes| bytes == [0, 0, 1]);
        rest = end.map(|end| &unit[end + 3..]);
        let unit = &unit[..end.unwrap_or(unit.len())];
        // The next start code may have more zeros.
        let size = unit.iter().rposition(|&byte| byte != 0);
        Some(&unit[..size.map_or(0, |last| last + 1)])
    })
}

fn after_start(stream: &[u8]) -> Option<&[u8]> {
    let start = stream.windows(3).position(|bytes| bytes == [0, 0, 1])?;
    Some(&stream[start + 3..])
}

pub struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub fn flag(&mut self) -> Result<bool, Trouble> {
        let byte = self.bytes.get(self.at / 8).ok_or(Trouble::Damaged)?;
        let bit = byte >> (7 - self.at % 8) & 1;
        self.at += 1;
        Ok(bit != 0)
    }

    pub fn number(&mut self, bits: u32) -> Result<u32, Trouble> {
        let mut number = 0;
        for _ in 0..bits {
            number = number << 1 | u32::from(self.flag()?);
        }
        Ok(number)
    }

    /// A number that is short if it is small.
    pub fn short(&mut self) -> Result<u32, Trouble> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 30 {
                return Err(Trouble::Damaged);
            }
        }
        Ok((1 << zeros) - 1 + self.number(zeros)?)
    }

    /// The same with a sign.
    pub fn signed(&mut self) -> Result<i32, Trouble> {
        let number = self.short()? as i32;
        Ok(if number & 1 != 0 {
            (number + 1) / 2
        } else {
            -(number / 2)
        })
    }

    /// The whole bytes after this place.
    pub fn rest(&self) -> &'a [u8] {
        &self.bytes[self.at.div_ceil(8).min(self.bytes.len())..]
    }
}
