//! Files, as modules open them.

use super::{error, Side};
use crate::disc::SECTOR;

/// Numbers of files that modules open; the main program's begin elsewhere.
const FIRST: u32 = 0x100;
const FAILED: u32 = u32::MAX;

impl Side {
    pub(crate) fn file_call(&mut self, function: u32, [a, b, c, d]: [u32; 4]) -> Option<u32> {
        Some(match function {
            4 => {
                let name = self.text(a);
                let found = self.disc.as_ref().and_then(|disc| disc.find(&name));
                let Some(file) = found else {
                    self.note(|| format!("a module opens {name}, which is not there"));
                    return Some(error::NO_FILE);
                };
                let free = (FIRST..).find(|n| !self.open_files.contains_key(n));
                let number = free.unwrap_or(FIRST);
                self.open_files.insert(number, (file, 0));
                number
            }
            5 => {
                if self.open_files.remove(&a).is_some() {
                    0
                } else {
                    FAILED
                }
            }
            6 => {
                let data = self.read_open_file(a, c.min(crate::side::MEMORY as u32));
                self.used += (data.len() / SECTOR) as u32 * 512;
                self.put(b, &data);
                data.len() as u32
            }
            8 => self.seek_open_file(a, b, c),
            // Devices of modules, for others to use by name: nobody did so far.
            20 | 21 => 0,
            _ => {
                self.note(|| format!("file function {function}: {a:X} {b:X} {c:X} {d:X}"));
                FAILED
            }
        })
    }

    pub(crate) fn seek_open_file(&mut self, number: u32, by: u32, from: u32) -> u32 {
        let Some((file, place)) = self.open_files.get_mut(&number) else {
            return FAILED;
        };
        let from = match from {
            1 => *place,
            2 => file.size,
            _ => 0,
        };
        *place = from.wrapping_add(by);
        *place
    }

    pub(crate) fn read_open_file(&mut self, number: u32, bytes: u32) -> Vec<u8> {
        let (Some((file, place)), Some(disc)) = (self.open_files.get_mut(&number), &mut self.disc)
        else {
            return Vec::new();
        };
        let count = bytes
            .min(file.size.saturating_sub(*place))
            .min(crate::bus::RAM_BYTES as u32) as usize;
        let mut data = Vec::with_capacity(count + SECTOR * 2);
        let skipped = *place as usize % SECTOR;
        let mut sector = file.sector + *place / SECTOR as u32;
        while data.len() < skipped + count {
            data.extend_from_slice(&disc.sector(sector));
            sector = sector.wrapping_add(1);
        }
        *place += count as u32;
        data.drain(..skipped);
        data.truncate(count);
        data
    }
}
