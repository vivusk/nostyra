//! Memory cards: 1024 sectors of 128 bytes, and the way they talk.

use nostyra_core_kit::state_fields;

use crate::memory::zeroed;

pub const SIZE: usize = 0x2_0000;
pub const SECTOR: usize = 0x80;
pub const SECTORS: u32 = 0x400;

/// Set until the console has written something: the card was just put in.
pub const NEW: u8 = 8;

const READ: u8 = b'R';
const WRITE: u8 = b'W';
const IDENTIFY: u8 = b'S';

pub struct Card {
    pub data: Box<[u8; SIZE]>,
    pub flags: u8,
    command: u8,
    /// Bytes exchanged since the card was addressed.
    step: u16,
    sector: u16,
    sum: u8,
    previous: u8,
    /// The sector on its way to the card.
    buffer: [u8; SECTOR],
}
// The data goes into states on its own, as one piece.
state_fields!(Card: flags, command, step, sector, sum, previous, buffer);

fn close_frame(frame: &mut [u8]) {
    if let Some((sum, content)) = frame.split_last_mut() {
        *sum = content.iter().fold(0, |sum, byte| sum ^ byte);
    }
}

impl Card {
    /// A formatted, empty card.
    pub fn new() -> Self {
        let mut card = Self {
            data: zeroed(),
            flags: NEW,
            command: 0,
            step: 0,
            sector: 0,
            sum: 0,
            previous: 0,
            buffer: [0; SECTOR],
        };
        card.format();
        card.flags = NEW;
        card
    }

    /// Writes an empty directory.
    pub fn format(&mut self) {
        self.flags &= !NEW;
        for (n, frame) in self.data[..0x2000]
            .as_chunks_mut::<SECTOR>()
            .0
            .iter_mut()
            .enumerate()
        {
            frame.fill(0);
            match n {
                0 | 63 => frame[..2].copy_from_slice(b"MC"),
                1..16 => {
                    frame[0] = 0xA0;
                    frame[8..10].fill(0xFF);
                }
                16..36 => {
                    frame[..4].fill(0xFF);
                    frame[8..10].fill(0xFF);
                }
                _ => {
                    frame.fill(0xFF);
                    continue;
                }
            }
            close_frame(frame);
        }
    }

    pub fn is_formatted(&self) -> bool {
        self.data.starts_with(b"MC")
    }

    pub fn sector(&self, n: u32) -> &[u8] {
        let at = (n & (SECTORS - 1)) as usize * SECTOR;
        &self.data[at..at + SECTOR]
    }

    /// For writing. That makes the card one that the console knows.
    pub fn sector_mut(&mut self, n: u32) -> &mut [u8] {
        self.flags &= !NEW;
        let at = (n & (SECTORS - 1)) as usize * SECTOR;
        &mut self.data[at..at + SECTOR]
    }

    /// Changes a directory frame and keeps its checksum right.
    pub fn change_frame(&mut self, n: u32, change: impl FnOnce(&mut [u8])) {
        let frame = self.sector_mut(n);
        change(frame);
        close_frame(frame);
    }

    /// The card is no longer addressed.
    pub fn rest(&mut self) {
        self.step = 0;
    }

    /// The card was addressed.
    pub fn start(&mut self) {
        self.step = 1;
        self.command = 0;
    }

    /// Exchanges a byte. The second value says whether the card goes on.
    pub fn exchange(&mut self, sent: u8) -> (u8, bool) {
        let step = self.step;
        self.step = step.saturating_add(1);
        let previous = std::mem::replace(&mut self.previous, sent);
        match step {
            0 => return (0xFF, false),
            1 => {
                self.command = sent;
                return (self.flags, matches!(sent, READ | WRITE | IDENTIFY));
            }
            2 => return (0x5A, true),
            3 => return (0x5D, true),
            _ => {}
        }
        if self.command == IDENTIFY {
            let answer = [0x5C, 0x5D, 4, 0, 0, 0x80];
            let at = usize::from(step - 4);
            return (*answer.get(at).unwrap_or(&0xFF), at < 5);
        }
        match step {
            4 => {
                self.sector = u16::from(sent) << 8;
                return (0, true);
            }
            5 => {
                self.sector |= u16::from(sent);
                self.sum = (self.sector >> 8) as u8 ^ sent;
                return (previous, true);
            }
            _ => {}
        }
        let is_there = u32::from(self.sector) < SECTORS;
        let at = usize::from(step - 6);
        if self.command == READ {
            let [high, low] = self.sector.to_be_bytes();
            return match at {
                0 => (0x5C, true),
                1 => (0x5D, true),
                2 if !is_there => (0xFF, true),
                3 if !is_there => (0xFF, false),
                2 => (high, true),
                3 => (low, true),
                4..=0x83 if is_there => {
                    let byte = self.sector(self.sector.into())[at - 4];
                    self.sum ^= byte;
                    (byte, true)
                }
                0x84 if is_there => (self.sum, true),
                0x85 if is_there => (b'G', false),
                _ => (0xFF, false),
            };
        }
        match at {
            0..=0x7F => {
                self.buffer[at] = sent;
                self.sum ^= sent;
                (previous, true)
            }
            0x80 => {
                self.sum ^= sent;
                (previous, true)
            }
            0x81 => (0x5C, true),
            0x82 => (0x5D, true),
            0x83 => {
                self.flags &= !NEW;
                let result = if !is_there {
                    0xFF
                } else if self.sum != 0 {
                    b'N'
                } else {
                    let buffer = self.buffer;
                    self.sector_mut(self.sector.into()).copy_from_slice(&buffer);
                    b'G'
                };
                (result, false)
            }
            _ => (0xFF, false),
        }
    }

    /// Whether the next answer takes the card longer than others.
    pub fn is_slow(&self) -> bool {
        self.command == READ && self.step == 7
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(card: &mut Card, bytes: &[u8]) -> Vec<u8> {
        card.start();
        let mut goes_on = true;
        let answers = bytes.iter().map(|&byte| {
            assert!(goes_on);
            let (answer, more) = card.exchange(byte);
            goes_on = more;
            answer
        });
        let answers = answers.collect();
        assert!(!goes_on, "more to come");
        answers
    }

    #[test]
    fn sectors_are_written_and_read_back() {
        let mut card = Card::new();
        assert_eq!(card.sector(0)[0x7F], 0x0E);
        assert_eq!(card.sector(1)[0x7F], 0xA0);
        let content: Vec<u8> = (0..128_u8).map(|i| i.wrapping_mul(3)).collect();
        let sum = content.iter().fold(0x02 ^ 0x41, |sum, byte| sum ^ byte);
        let mut write = vec![b'W', 0, 0, 2, 0x41];
        write.extend(&content);
        write.extend([sum, 0, 0, 0]);
        let answers = talk(&mut card, &write);
        assert_eq!(answers[..5], [NEW, 0x5A, 0x5D, 0, 2]);
        assert_eq!(answers[write.len() - 3..], [0x5C, 0x5D, b'G']);
        assert_eq!(card.sector(0x241), content);

        let mut read = vec![0; 5 + 4 + 128 + 2];
        read[..5].copy_from_slice(&[b'R', 0, 0, 2, 0x41]);
        let answers = talk(&mut card, &read);
        assert_eq!(answers[..9], [0, 0x5A, 0x5D, 0, 2, 0x5C, 0x5D, 2, 0x41]);
        assert_eq!(answers[9..137], content);
        assert_eq!(answers[137..], [sum, b'G']);

        let last = write.len() - 4;
        write[last] ^= 1;
        assert_eq!(talk(&mut card, &write).last(), Some(&b'N'));
        write[3] = 4;
        assert_eq!(talk(&mut card, &write).last(), Some(&0xFF));
        let far = [b'R', 0, 0, 4, 0, 0, 0, 0, 0];
        assert_eq!(talk(&mut card, &far)[7..], [0xFF, 0xFF]);
        let identity = talk(&mut card, &[b'S', 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(identity[1..], [0x5A, 0x5D, 0x5C, 0x5D, 4, 0, 0, 0x80]);
    }
}
