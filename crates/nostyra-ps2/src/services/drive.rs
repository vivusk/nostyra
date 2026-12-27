//! The disc drive.

use super::{words, Answer, SECTOR_TIME};
use crate::bus::RAM_BYTES;
use crate::console::Console;
use crate::disc::{File, SECTOR};

/// What `sceCdDiskReady` says: done.
const READY: u32 = 2;
const DVD: u32 = 0x14;
const PAUSED: u32 = 0x0A;

/// Reading in the background, as films and music do it.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Stream {
    sector: u32,
    runs: bool,
}

kept!(Stream { sector, runs });

/// The description of a file as the drive's library has it.
pub fn description(name: &str, file: File) -> Vec<u8> {
    let mut out = words(&[file.sector, file.size]);
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let mut text = [0; 16];
    for (to, from) in text.iter_mut().zip(name.bytes().take(15)) {
        *to = from;
    }
    out.extend(text);
    let [year, month, day, hour, minute, second] = file.date;
    out.extend([0, second, minute, hour, day, month]);
    out.extend((1900 + u16::from(year)).to_le_bytes());
    out
}

impl Console {
    pub(super) fn serve_drive_start(&mut self) -> Answer {
        (words(&[0, 0x200, 0x200, 0]), Vec::new(), 0)
    }

    pub(super) fn serve_drive_ready(&mut self) -> Answer {
        (words(&[READY]), Vec::new(), 0)
    }

    /// `sceCdSearchFile`: the length of the question tells which layout it has.
    pub(super) fn serve_search(&mut self, at: u32, size: u32) -> Answer {
        let (path, to) = if size > 0x124 {
            (0x24, 0x124)
        } else {
            (0x20, 0x120)
        };
        let name = self.side_text(at + path);
        let to = self.side.word(at + to);
        let found = self.side.disc.as_ref().and_then(|disc| disc.find(&name));
        match found {
            Some(file) => {
                let more = vec![(to, description(&name, file))];
                (words(&[1, 0, 0, 0]), more, SECTOR_TIME)
            }
            None => {
                self.note(|| format!("the search finds no {name}"));
                (words(&[0, 0, 0, 0]), Vec::new(), SECTOR_TIME)
            }
        }
    }

    /// Reads for a stretch of main memory; no more than fits there.
    fn sectors_for(&mut self, to: u32, first: u32, count: u32) -> Vec<u8> {
        let room = RAM_BYTES as u32 - (to & (RAM_BYTES as u32 - 1));
        self.sectors(first, count.min(room.div_ceil(SECTOR as u32)))
    }

    /// Up to as much as main memory holds.
    fn sectors(&mut self, first: u32, count: u32) -> Vec<u8> {
        let count = count.min((RAM_BYTES / SECTOR) as u32);
        let mut data = Vec::with_capacity(count as usize * SECTOR);
        if let Some(disc) = &mut self.side.disc {
            for i in 0..count {
                data.extend_from_slice(&disc.sector(first.wrapping_add(i)));
            }
        }
        data
    }

    /// Commands that take the drive's time.
    pub(super) fn serve_drive(&mut self, function: u32, at: u32) -> Answer {
        let word = |i: u32| self.side.word(at + i * 4);
        let [first, count, to, mode, rest, place] = std::array::from_fn(|i| word(i as u32));
        let ready = words(&[READY]);
        match function {
            1 => {
                let kind = mode >> 16 & 0xFF;
                if kind != 0 {
                    self.note(|| format!("sectors of kind {kind} are asked for"));
                }
                let data = self.sectors_for(to, first, count);
                let time = u64::from(count) * SECTOR_TIME;
                let mut more = vec![(to, data)];
                if rest != 0 {
                    // Nothing is left for the main processor to put into place.
                    more.push((rest, vec![0; 16]));
                }
                if place != 0 {
                    more.push((place, words(&[count.wrapping_mul(SECTOR as u32)])));
                }
                (Vec::new(), more, time)
            }
            5..=8 | 0x0E => (ready, Vec::new(), 0),
            9 => self.serve_stream(first, count, to, mode),
            0x0F => {
                // All parts together get no more than main memory holds.
                let mut left = (RAM_BYTES / SECTOR) as u32;
                let (mut more, mut time) = (Vec::new(), 0);
                for i in 0..64 {
                    let [first, count, to] =
                        std::array::from_fn(|j| self.side.word(at + i * 12 + j as u32 * 4));
                    if first == u32::MAX || count == u32::MAX || left == 0 {
                        break;
                    }
                    let count = count.min(left);
                    left -= count;
                    let data = self.sectors_for(to, first, count);
                    time += u64::from(count) * SECTOR_TIME;
                    if to & 1 == 0 {
                        more.push((to, data));
                    } else {
                        self.put_aside(to & !1, &data);
                    }
                }
                (Vec::new(), more, time)
            }
            0x0D => {
                let data = self.sectors(first, count);
                self.put_aside(to, &data);
                (Vec::new(), Vec::new(), u64::from(count) * SECTOR_TIME)
            }
            _ => {
                self.note(|| format!("drive command {function:X} {first:X} {count:X} {to:X}"));
                (words(&[1]), Vec::new(), 0)
            }
        }
    }

    /// Into the other computer's own memory.
    fn put_aside(&mut self, to: u32, data: &[u8]) {
        let from = to as usize & (self.side.memory.len() - 1);
        let room = (self.side.memory.len() - from).min(data.len());
        self.side.memory[from..from + room].copy_from_slice(&data[..room]);
    }

    fn serve_stream(&mut self, first: u32, count: u32, to: u32, command: u32) -> Answer {
        let stream = &mut self.side.stream;
        let mut more = Vec::new();
        let result = match command {
            1 => {
                *stream = Stream {
                    sector: first,
                    runs: true,
                };
                1
            }
            2 if stream.runs => {
                let from = stream.sector;
                stream.sector = from.wrapping_add(count);
                more.push((to, self.sectors_for(to, from, count)));
                count
            }
            3 => {
                stream.runs = false;
                1
            }
            4 => {
                stream.sector = first;
                1
            }
            _ => 1,
        };
        let time = more.len() as u64 * u64::from(count) * SECTOR_TIME / 4;
        (words(&[result]), more, time)
    }

    /// Commands that are answered at once.
    pub(super) fn serve_drive_questions(&mut self, function: u32, at: u32) -> Answer {
        let first = self.side.word(at);
        let result = match function {
            1 => {
                let [a, b, c, d, rest @ ..] = self.side.time_and_date();
                vec![
                    1,
                    u32::from_le_bytes([a, b, c, d]),
                    u32::from_le_bytes(rest),
                ]
            }
            3 => vec![DVD],
            4 => vec![0],
            5 => vec![1, 0],
            0x0C => vec![PAUSED],
            0x22 | 0x23 | 0x16 => vec![1],
            0x0E | 0x0F => vec![1, 0],
            // The settings of the console: none were ever made.
            0x10 => vec![0; 0x102],
            _ => {
                self.note(|| format!("drive question {function:X} {first:X}"));
                vec![1, 0, 0, 0]
            }
        };
        (words(&result), Vec::new(), 0)
    }
}
