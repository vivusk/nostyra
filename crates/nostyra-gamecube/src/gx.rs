//! The graphics processor's command stream.

use crate::console::Console;
use crate::hw::Hw;

const COMMANDS_PER_LOOK: usize = 32;

/// What a program has the graphics processor do, for measuring.
#[derive(Default, Clone, Copy, Debug)]
pub struct Load {
    pub draws: u64,
    pub vertices: u64,
    pub triangles: u64,
    pub vertex_bytes: u64,
    pub lists: u64,
    pub registers: u64,
    pub copies: u64,
    pub texture_copies: u64,
    /// Draws by the number of their colour stages.
    pub stages: [u32; 17],
}

pub struct Gx {
    /// The processor's gather pipe.
    pipe: Vec<u8>,
    /// Commands taken from memory, not yet understood in full.
    stream: Vec<u8>,
    pub cp: [u32; 256],
    pub xf: Vec<u32>,
    pub bp: [u32; 256],
    pub load: Load,
    distance: u32,
    finish: bool,
    token: Option<(u16, bool)>,
    /// The last commands, and what was not one.
    last: [u8; 8],
    pub lost: Vec<String>,
}

impl Default for Gx {
    fn default() -> Self {
        let mut bp = [0; 256];
        bp[0xFE] = 0xFF_FFFF;
        Self {
            pipe: Vec::with_capacity(64),
            stream: Vec::new(),
            cp: [0; 256],
            xf: vec![0; 0x1060],
            bp,
            load: Load::default(),
            distance: 0,
            finish: false,
            token: None,
            last: [0; 8],
            lost: Vec::new(),
        }
    }
}

/// The registers of the ring of commands in memory; low half first.
mod ring {
    pub const STATUS: u32 = 0x00;
    pub const CONTROL: u32 = 0x02;
    pub const BASE: u32 = 0x20;
    pub const END: u32 = 0x24;
    pub const DISTANCE: u32 = 0x30;
    pub const WRITE: u32 = 0x34;
    pub const READ: u32 = 0x38;
    pub const STOP: u32 = 0x3C;
}

fn pair(hw: &Hw, at: u32) -> u32 {
    u32::from(hw.get(at + 2)) << 16 | u32::from(hw.get(at))
}

fn set_pair(hw: &mut Hw, at: u32, value: u32) {
    hw.set(at, value as u16);
    hw.set(at + 2, (value >> 16) as u16);
}

impl Gx {
    pub fn interrupt(&self, hw: &Hw) -> bool {
        let control = hw.get(ring::CONTROL);
        control & 0x20 != 0 && self.at_stop(hw)
    }

    fn at_stop(&self, hw: &Hw) -> bool {
        hw.get(ring::CONTROL) & 2 != 0 && pair(hw, ring::READ) == pair(hw, ring::STOP)
    }

    pub fn cp_read(&self, at: u32, hw: &Hw) -> u16 {
        match at {
            // Idle, and all commands read.
            ring::STATUS => {
                let empty = self.distance == 0;
                0x0C & if empty { 0x0C } else { 0 } | u16::from(self.at_stop(hw)) << 4
            }
            ring::DISTANCE => self.distance as u16,
            0x32 => (self.distance >> 16) as u16,
            _ => hw.get(at),
        }
    }

    pub fn cp_write(&mut self, at: u32, value: u16, hw: &mut Hw) {
        match at {
            ring::STATUS | 0x04 => {}
            _ => hw.set(at, value),
        }
        if at == ring::DISTANCE || at == 0x32 {
            self.distance = pair(hw, ring::DISTANCE);
        }
    }

    /// Bytes of one vertex, from the descriptors.
    pub fn vertex_bytes(&self, format: usize) -> usize {
        let (low, high) = (self.cp[0x50], self.cp[0x60]);
        let (a, b, c) = (
            self.cp[0x70 + format],
            self.cp[0x80 + format],
            self.cp[0x90 + format],
        );
        let component = |kind: u32| [1, 1, 2, 2, 4, 4, 4, 4][(kind & 7) as usize];
        let colour = |kind: u32| [2, 3, 4, 2, 3, 4, 4, 4][(kind & 7) as usize];
        let part = |how: u32, direct: usize| match how & 3 {
            0 => 0,
            1 => direct,
            2 => 1,
            _ => 2,
        };
        let mut bytes = (low & 0x1FF).count_ones() as usize;
        bytes += part(low >> 9, component(a >> 1) * if a & 1 != 0 { 3 } else { 2 });
        let normals = if a >> 9 & 1 != 0 { 9 } else { 3 };
        let indices = if normals == 9 && a >> 31 != 0 { 3 } else { 1 };
        let how = low >> 11 & 3;
        bytes += part(how, component(a >> 10) * normals) * if how >= 2 { indices } else { 1 };
        bytes += part(low >> 13, colour(a >> 14));
        bytes += part(low >> 15, colour(a >> 18));
        let coordinates = [
            a >> 21,
            b,
            b >> 9,
            b >> 18,
            b >> 27,
            c >> 5,
            c >> 14,
            c >> 23,
        ];
        for (i, format) in coordinates.iter().enumerate() {
            let count = if format & 1 != 0 { 2 } else { 1 };
            bytes += part(high >> (2 * i), component(format >> 1) * count);
        }
        bytes
    }

    /// The processor gives the pipe a new place, which empties it.
    pub fn reset_pipe(&mut self) {
        self.pipe.clear();
    }

    /// Where the stream stands, for a look from outside.
    pub fn describe(&self) -> String {
        let first = &self.stream[..self.stream.len().min(32)];
        format!(
            "distance {} waiting {} in the pipe {} first {first:02X?} vertex {:X} {:X}",
            self.distance,
            self.stream.len(),
            self.pipe.len(),
            self.cp[0x50],
            self.cp[0x60],
        )
    }

    fn count_draw(&mut self, kind: u8, count: u64, bytes: usize) {
        self.load.draws += 1;
        self.load.vertices += count;
        self.load.vertex_bytes += bytes as u64;
        self.load.triangles += match kind {
            0 | 1 => count / 2,
            2 => count / 3,
            3 | 4 => count.saturating_sub(2),
            _ => 0,
        };
        self.load.stages[(self.bp[0] >> 10 & 15) as usize + 1] += 1;
    }

    fn bp_write(&mut self, word: u32) {
        let (register, value) = ((word >> 24) as usize, word & 0xFF_FFFF);
        // The mask counts for the next register only.
        let mask = std::mem::replace(&mut self.bp[0xFE], 0xFF_FFFF);
        let value = self.bp[register] & !mask | value & mask;
        self.bp[register] = value;
        self.load.registers += 1;
        match register {
            0x45 if value & 2 != 0 => self.finish = true,
            0x47 => self.token = Some((value as u16, false)),
            0x48 => self.token = Some((value as u16, true)),
            0x52 => {
                if value & 0x4000 != 0 {
                    self.load.copies += 1;
                } else {
                    self.load.texture_copies += 1;
                }
            }
            _ => {}
        }
    }

    /// Runs one command; how many bytes it had, or none if some are missing. `list` gets
    /// the place of a list to call.
    fn command(&mut self, data: &[u8], ram: &[u8], list: &mut Option<(u32, u32)>) -> Option<usize> {
        let word = |at: usize| -> Option<u32> {
            Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
        };
        let half = |at: usize| -> Option<u32> {
            Some(u32::from(u16::from_be_bytes(
                data.get(at..at + 2)?.try_into().ok()?,
            )))
        };
        let code = *data.first()?;
        Some(match code {
            0x08 => {
                let value = word(2)?;
                self.cp[data[1] as usize] = value;
                self.load.registers += 1;
                6
            }
            0x10 => {
                let (count, at) = (half(1)? as usize + 1, half(3)? as usize);
                let bytes = 5 + count * 4;
                let values = data.get(5..bytes)?;
                for (i, value) in values.chunks_exact(4).enumerate() {
                    if let Some(place) = self.xf.get_mut(at + i) {
                        *place = u32::from_be_bytes([value[0], value[1], value[2], value[3]]);
                    }
                }
                self.load.registers += count as u64;
                bytes
            }
            0x20 | 0x28 | 0x30 | 0x38 => {
                let (index, place) = (half(1)? as usize, half(3)? as usize);
                let array = 12 + (code as usize - 0x20) / 8;
                let base = (self.cp[0xA0 + array] & 0x3FF_FFFF) as usize;
                let from = base + index * (self.cp[0xB0 + array] & 0xFF) as usize;
                for i in 0..(place >> 12) + 1 {
                    let value = ram.get(from + i * 4..from + i * 4 + 4);
                    let to = self.xf.get_mut((place & 0xFFF) + i);
                    if let (Some(value), Some(to)) = (value, to) {
                        *to = u32::from_be_bytes([value[0], value[1], value[2], value[3]]);
                    }
                }
                5
            }
            0x40 => {
                *list = Some((word(1)?, word(5)?));
                9
            }
            0x61 => {
                self.bp_write(word(1)?);
                5
            }
            0x80..=0xBF => {
                let count = half(1)? as usize;
                let bytes = 3 + count * self.vertex_bytes(code as usize & 7);
                data.get(3..bytes)?;
                self.count_draw(code >> 3 & 7, count as u64, bytes - 3);
                bytes
            }
            0x00 | 0x48 => 1,
            _ => {
                if self.lost.len() < 8 {
                    let near = &data[..data.len().min(16)];
                    self.lost
                        .push(format!("{near:02X?} after {:02X?}", self.last));
                }
                1
            }
        })
        .inspect(|_| {
            self.last.rotate_right(1);
            self.last[0] = code;
        })
    }

    /// Runs what is complete; returns how many bytes were used.
    fn run(&mut self, data: &[u8], ram: &[u8], inside_list: bool) -> usize {
        let mut at = 0;
        while at < data.len() {
            let mut list = None;
            let Some(bytes) = self.command(&data[at..], ram, &mut list) else {
                break;
            };
            at += bytes;
            if let (Some((from, bytes)), false) = (list, inside_list) {
                let from = (from & 0x3FF_FFFF) as usize;
                self.load.lists += 1;
                if let Some(list) = ram.get(from..from + bytes as usize) {
                    self.run(list, ram, true);
                }
            }
        }
        at
    }
}

impl Console {
    /// The processor writes to the gather pipe.
    pub fn gather(&mut self, value: u64, bytes: usize) {
        self.gx
            .pipe
            .extend_from_slice(&value.to_be_bytes()[8 - bytes..]);
        if self.gx.pipe.len() < 32 {
            return;
        }
        let write = self.hw.get32(0x3014) & 0x03FF_FFE0;
        let line: Vec<u8> = self.gx.pipe.drain(..32).collect();
        if let Some(block) = self.ram_block(write, 32) {
            block.copy_from_slice(&line);
        }
        let end = self.hw.get32(0x3010) & 0x03FF_FFE0;
        let next = if write == end {
            self.hw.get32(0x300C) & 0x03FF_FFE0
        } else {
            write + 32
        };
        self.hw.set32(0x3014, next);
        // Linked: the graphics processor reads the same ring.
        if self.hw.get(ring::CONTROL) & 0x10 != 0 {
            set_pair(&mut self.hw, ring::WRITE, next);
            self.gx.distance += 32;
            // The rest is looked at when the slice ends.
            if self.gx.distance as usize >= COMMANDS_PER_LOOK * 32 {
                self.run_commands();
            }
        }
    }

    /// Reads commands from the ring as far as it is allowed to.
    pub fn run_commands(&mut self) {
        let base = pair(&self.hw, ring::BASE) & !31;
        let end = pair(&self.hw, ring::END) & !31;
        let mut read = pair(&self.hw, ring::READ) & !31;
        let mut moved = false;
        while self.gx.distance >= 32
            && self.hw.get(ring::CONTROL) & 1 != 0
            && !self.gx.at_stop(&self.hw)
        {
            let from = (read & 0x03FF_FFE0) as usize;
            if let Some(line) = self.ram.get(from..from + 32) {
                self.gx.stream.extend_from_slice(line);
            }
            read = if read == end { base } else { read + 32 };
            set_pair(&mut self.hw, ring::READ, read);
            self.gx.distance -= 32;
            moved = true;
        }
        if !moved {
            return;
        }
        let stream = std::mem::take(&mut self.gx.stream);
        let used = self.gx.run(&stream, &self.ram, false);
        self.gx.stream = stream;
        self.gx.stream.drain(..used);
        let mut flags = 0;
        if std::mem::take(&mut self.gx.finish) {
            flags |= 8;
        }
        if let Some((token, interrupt)) = self.gx.token.take() {
            self.hw.set(0x100E, token);
            if interrupt {
                flags |= 4;
            }
        }
        if flags != 0 {
            self.hw.set(0x100A, self.hw.get(0x100A) | flags);
        }
        self.look_for_interrupts();
    }
}
