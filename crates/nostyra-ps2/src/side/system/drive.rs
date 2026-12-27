//! The library for the disc drive, as modules call it.

use super::threads::Wait;
use super::Side;
use crate::disc::SECTOR;
use crate::side::cpu::GP;
use crate::side::Due;

/// Cycles for a sector. Not measured: the own choice of 4 MB a second, see `services`.
const SECTOR_TIME: u64 = 18_000;
/// Cycles to go to another place, however far. The own choice of 3 milliseconds, much less
/// than a real drive takes.
const SEEK_TIME: u64 = 100_000;

const DVD: u32 = 0x14;
const READY: u32 = 2;
const PAUSED: u32 = 0x0A;
/// What a function is told that wants to know when the drive is done.
const HAS_READ: u32 = 1;
const HAS_MOVED: u32 = 4;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Drive {
    busy: Option<u32>,
    /// Told when something is done.
    function: u32,
    gp: u32,
    place: u32,
    /// Reading ahead: the next sector, and whether it goes on.
    stream: u32,
    streams: bool,
}

kept!(Drive {
    busy,
    function,
    gp,
    place,
    stream,
    streams
});

impl Side {
    fn read_sectors(&mut self, first: u32, count: u32, to: u32) {
        let room = crate::side::MEMORY as u32 - (to & (crate::side::MEMORY as u32 - 1));
        for i in 0..count.min(room.div_ceil(SECTOR as u32)) {
            if let Some(disc) = &mut self.disc {
                let data = disc.sector(first.wrapping_add(i));
                self.put(to + i * SECTOR as u32, &data);
            }
        }
    }

    pub(crate) fn drive_call(&mut self, function: u32, [a, b, c, d]: [u32; 4]) -> Option<u32> {
        Some(match function {
            4 | 5 | 15 | 38 | 36 | 75 | 71 | 52 | 14 => 1,
            // Where, how many, to where.
            6 | 62 | 66 => {
                if self.system.drive.busy.is_some() {
                    return Some(0);
                }
                let far = self.system.drive.place != a;
                self.read_sectors(a, b, c);
                self.system.drive.place = a.wrapping_add(b);
                self.system.drive.busy = Some(HAS_READ);
                let seek = if far { SEEK_TIME } else { 0 };
                let time = seek + u64::from(b.min(1 << 16)) * SECTOR_TIME;
                self.plan(time, Due::Drive);
                1
            }
            7 => {
                self.system.drive.place = a;
                self.system.drive.busy = Some(HAS_MOVED);
                self.plan(SEEK_TIME, Due::Drive);
                1
            }
            8 => 0,
            10 => {
                let name = self.text(b);
                let found = self.disc.as_ref().and_then(|disc| disc.find(&name));
                let Some(file) = found else {
                    self.note(|| format!("a module looks for {name}, which is not there"));
                    return Some(0);
                };
                let data = crate::services::drive::description(&name, file);
                self.put(a, &data);
                1
            }
            // Waits for the drive, or asks whether it is busy.
            11 if self.system.drive.busy.is_none() => 0,
            11 if a & 1 != 0 => 1,
            11 => {
                self.wait_for(Wait::Drive);
                return None;
            }
            12 => DVD,
            13 => READY,
            16 | 17 => self.drive_time(function, a, b),
            21 => u32::from(self.system.drive.busy.is_none()),
            // Cards ask by the second number.
            24 | 51 => {
                let time = self.time_and_date();
                self.put(a, &time);
                1
            }
            28 | 90 => PAUSED,
            37 => {
                let old = self.system.drive.function;
                self.system.drive.function = a;
                self.system.drive.gp = self.cpu.r[GP];
                old
            }
            39 => {
                self.system.drive.busy = None;
                self.cancel(Due::Drive);
                1
            }
            44 => 0,
            56 => 1,
            // How many, to where; tells about errors.
            57 => {
                let drive = &mut self.system.drive;
                if !drive.streams {
                    return Some(0);
                }
                let from = drive.stream;
                drive.stream = from.wrapping_add(a);
                self.read_sectors(from, a, b);
                self.give(d, 0);
                self.used += (a.min(64) * SECTOR_TIME as u32) / 8;
                a
            }
            58 | 77 => {
                self.system.drive.stream = a;
                1
            }
            59 => {
                (self.system.drive.stream, self.system.drive.streams) = (a, true);
                1
            }
            60 => 0,
            61 => {
                self.system.drive.streams = false;
                1
            }
            67 | 68 => 1,
            _ => {
                self.note(|| format!("drive function {function}: {a:X} {b:X} {c:X} {d:X}"));
                0
            }
        })
    }

    /// Between sectors and minutes, seconds and 75ths of them.
    fn drive_time(&mut self, function: u32, a: u32, b: u32) -> u32 {
        let two = |value: u32| (value / 10 * 16 + value % 10) as u8;
        if function == 17 {
            let whole = a.wrapping_add(150);
            let time = [two(whole / 4500), two(whole / 75 % 60), two(whole % 75), 0];
            self.put(b, &time);
            return b;
        }
        let time = self.read32(a).to_le_bytes();
        let [minute, second, sector, _] = time.map(|b| u32::from(b >> 4) * 10 + u32::from(b & 15));
        ((minute * 60 + second) * 75 + sector).wrapping_sub(150)
    }

    pub(crate) fn drive_done(&mut self) {
        let Some(what) = self.system.drive.busy.take() else {
            return;
        };
        let (function, gp) = (self.system.drive.function, self.system.drive.gp);
        if function != 0 {
            self.soon(function, gp, [what, 0]);
        }
        for thread in self.waiting(|wait| *wait == Wait::Drive) {
            self.go_on(thread, 0);
        }
    }
}
