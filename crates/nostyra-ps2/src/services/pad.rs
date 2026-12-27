//! The game pads. Their module writes what it reads from them into main memory at every
//! field, into one of two places in turn.

use super::{words, Answer};
use crate::console::Console;

/// Which of the two layouts a program's library has, and where its places are.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Port {
    pub place: u32,
    pub new: bool,
    pub frame: u32,
    pub port: u32,
}

kept!(Port {
    place,
    new,
    frame,
    port
});

const STABLE: u8 = 6;
/// A pad with sticks, whose buttons do not tell how hard they are pressed.
const WITH_STICKS: u8 = 0x73;

impl Console {
    pub(super) fn serve_pads(&mut self, new: bool, at: u32) -> Answer {
        let word = |i: u32| self.side.word(at + i * 4);
        let mut buffer: Vec<u32> = (0..32).map(word).collect();
        let (command, port, slot) = (buffer[0], buffer[1], buffer[2]);
        // Both versions have the same commands with other numbers.
        let command = if new {
            command
        } else {
            match command {
                0x8000_0100 => 0x01,
                0x8000_0102..=0x8000_0104 => command & 0xFFF,
                0x8000_0105 => 0x06,
                0x8000_0106 => 0x07,
                0x8000_0107 => 0x08,
                0x8000_0108 => 0x09,
                0x8000_0109 => 0x0A,
                0x8000_010B => 0x0C,
                0x8000_010C => 0x0D,
                0x8000_010D => 0x0E,
                0x8000_010E => 0x0F,
                _ => 0,
            }
        };
        match command {
            0x01 => {
                self.note(|| format!("pad {port}/{slot} opened, new {new}"));
                let place = buffer[4];
                self.side.pads.retain(|pad| pad.port != port);
                if slot == 0 {
                    self.side.pads.push(Port {
                        place,
                        new,
                        frame: 0,
                        port,
                    });
                }
                buffer[3] = 1;
                buffer[5] = 0;
            }
            0x0E => {
                self.side.pads.retain(|pad| pad.port != port);
                buffer[3] = 1;
            }
            0x0F => {
                self.side.pads.clear();
                buffer[3] = 1;
            }
            0x06..=0x08 => buffer[5] = 1,
            0x09 => buffer[3] = 0,
            0x0A => buffer[4] = 0,
            0x0C => buffer[3] = 2,
            0x0D => buffer[3] = 1,
            0x10 => buffer[3] = 1,
            0x12 => buffer[3] = 0x0400,
            // The mode of a pad of the old version: with sticks, the only one it has.
            0x104 => {
                buffer[5] = match (buffer[3], buffer[4]) {
                    (1, _) => 7,
                    (4, u32::MAX) => 1,
                    (4, _) => 7,
                    _ => 0,
                }
            }
            _ => {
                let command = buffer[0];
                self.note(|| format!("pad command {command:X}"));
                buffer[3] = 1;
            }
        }
        (words(&buffer), Vec::new(), 0)
    }

    pub(super) fn show_pads(&mut self) {
        let mut pads = std::mem::take(&mut self.side.pads);
        for pad in &mut pads {
            pad.frame += 1;
            let here = pad.port == 0;
            let mut report = [0u8; 32];
            report[1] = WITH_STICKS;
            report[2..4].copy_from_slice(&self.side.held[0].buttons.to_le_bytes());
            report[4..8].copy_from_slice(&self.side.held[0].sticks);
            let state = if here { STABLE } else { 0 };
            let length = if here { 8u32 } else { 0 };
            let entry = if pad.new {
                let mut entry = vec![0u8; 0x80];
                entry[..32].copy_from_slice(&report);
                entry[0x50..0x54].copy_from_slice(&[4, 0, 7, 0]);
                entry[0x58..0x5C].copy_from_slice(&pad.frame.to_le_bytes());
                entry[0x60..0x64].copy_from_slice(&length.to_le_bytes());
                entry[0x64] = 1;
                entry[0x65] = WITH_STICKS;
                entry[0x66] = 3;
                entry[0x67] = 1;
                entry[0x68] = 2;
                entry[0x69] = 1;
                entry[0x70] = state;
                entry[0x72] = 1;
                entry
            } else {
                let mut entry = vec![0u8; 0x40];
                entry[..4].copy_from_slice(&pad.frame.to_le_bytes());
                entry[4] = state;
                entry[6] = 1;
                entry[8..0x28].copy_from_slice(&report);
                entry[0x28..0x2C].copy_from_slice(&length.to_le_bytes());
                entry[0x2D] = 2;
                entry[0x2E] = 3;
                entry
            };
            let to = pad.place + (pad.frame & 1) * entry.len() as u32;
            self.put(to, &entry);
        }
        self.side.pads = pads;
    }
}
