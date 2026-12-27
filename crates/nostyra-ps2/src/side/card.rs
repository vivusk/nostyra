//! A memory card of 8 MB: 16384 pages of 512 bytes, each with sixteen more that programs
//! use for checks. Pages are erased sixteen at a time. The file of a card holds just these
//! bytes.

pub const PAGE: usize = 512 + 16;
pub const PAGES: usize = 16 << 10;
pub const BLOCK: usize = 16;
pub const BYTES: usize = PAGE * PAGES;

/// What every answer has near its end, before the byte that the program chose.
const GOOD: u8 = 0x2B;

#[derive(Clone, PartialEq, Debug)]
pub struct Card {
    /// Nothing is in the slot without it.
    data: Option<Vec<u8>>,
    /// Changed since somebody last asked.
    changed: bool,
    last: u8,
    page: usize,
    at: usize,
}

kept!(Card {
    data,
    changed,
    last,
    page,
    at
});

impl Default for Card {
    fn default() -> Self {
        Self {
            data: None,
            changed: false,
            last: 0x55,
            page: 0,
            at: 0,
        }
    }
}

fn sum(data: &[u8]) -> u8 {
    data.iter().fold(0, |sum, byte| sum ^ byte)
}

impl Card {
    pub fn is_possible(&self) -> bool {
        let fits = self.data.as_ref().is_none_or(|data| data.len() == BYTES);
        fits && self.page < PAGES && self.at <= 1 << 30
    }

    /// Puts a card in; `None` if this is not what a card holds.
    pub fn insert(&mut self, data: Vec<u8>) -> Option<()> {
        (data.len() == BYTES).then(|| {
            *self = Self {
                data: Some(data),
                ..Self::default()
            };
        })
    }

    /// A card that was never used.
    pub fn insert_new(&mut self) {
        let _ = self.insert(vec![0xFF; BYTES]);
    }

    pub fn data(&self) -> Option<&[u8]> {
        self.data.as_deref()
    }

    pub fn data_mut(&mut self) -> Option<&mut [u8]> {
        self.data.as_deref_mut()
    }

    /// Somebody wrote into what `data_mut` gives.
    pub fn set_changed(&mut self) {
        self.changed = true;
    }

    /// Whether it was written since this was last asked.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    pub fn answer(&mut self, sent: &[u8]) -> Option<Vec<u8>> {
        let data = self.data.as_mut()?;
        let byte = |i: usize| sent.get(i).copied().unwrap_or(0);
        let mut out = vec![0xFF; sent.len()];
        let mut end = [GOOD, self.last];
        let mut put = |at: usize, part: &[u8]| {
            for (to, from) in out.iter_mut().skip(at).zip(part) {
                *to = *from;
            }
        };
        match byte(1) {
            // Where to erase, write or read next.
            0x21..=0x23 => {
                let page = u32::from_le_bytes([byte(2), byte(3), byte(4), byte(5)]);
                (self.page, self.at) = (page as usize % PAGES, 0);
            }
            0x26 => {
                let mut kind = vec![0x00, 0x02, BLOCK as u8, 0x00];
                kind.extend((PAGES as u32).to_le_bytes());
                kind.push(sum(&kind));
                put(2, &[GOOD]);
                put(3, &kind);
                put(12, &[self.last]);
                return Some(out);
            }
            0x27 => self.last = byte(2),
            0x28 => {
                put(2, &[GOOD, self.last, 0x55]);
                return Some(out);
            }
            0x42 => {
                let count = usize::from(byte(2));
                let from = self.page * PAGE + self.at;
                let to = (from + count).min((self.page + 1) * PAGE);
                for (i, place) in data[from.min(to)..to].iter_mut().enumerate() {
                    // Writing only clears bits; setting them takes erasing.
                    *place &= byte(3 + i);
                }
                self.at += count;
                self.changed = true;
            }
            0x43 => {
                let count = usize::from(byte(2));
                let from = self.page * PAGE + self.at;
                let to = (from + count).min((self.page + 1) * PAGE);
                let part = data[from.min(to)..to].to_vec();
                self.at += count;
                put(2, &[GOOD, self.last]);
                put(4, &part);
                put(4 + count, &[sum(&part), self.last]);
                return Some(out);
            }
            0x82 => {
                let first = self.page / BLOCK * BLOCK * PAGE;
                data[first..first + BLOCK * PAGE].fill(0xFF);
                self.changed = true;
            }
            0x11 | 0x12 | 0x81 | 0xBF | 0xF3 | 0xF7 => {}
            _ => end = [0xFF; 2],
        }
        put(sent.len().saturating_sub(2), &end);
        Some(out)
    }
}
