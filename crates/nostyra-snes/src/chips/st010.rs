//! ST010 (F1 ROC II): racing mathematics on 4 KiB of battery RAM that the chip shares with
//! the console. The commands run at once instead of over the chip's few microseconds.

use super::st010_tables::Tables;
use crate::memory_map::{MemoryMap, PAGE, SRAM_AT};

const COMMAND: usize = 0x20;
const START: usize = 0x21;
const RUN: u8 = 0x80;

pub struct St010 {
    tables: Tables,
}

/// Banks $68-$6F hold the RAM; writes take the register path to notice commands.
pub fn map_pages(map: &mut MemoryMap) {
    for bank in (0x68..0x70).chain(0xE8..0xF0) {
        map.map_ram_page(bank * 16, SRAM_AT, 8, false);
    }
}

/// The RAM as 16-bit words at byte offsets.
struct Words<'a>(&'a mut [u8]);

impl Words<'_> {
    fn get(&self, at: usize) -> i16 {
        i16::from_le_bytes([self.0[at % PAGE], self.0[(at + 1) % PAGE]])
    }

    fn set(&mut self, at: usize, value: i16) {
        let [low, high] = value.to_le_bytes();
        (self.0[at % PAGE], self.0[(at + 1) % PAGE]) = (low, high);
    }

    fn get_long(&self, at: usize) -> u32 {
        u32::from(self.get(at) as u16) | u32::from(self.get(at + 2) as u16) << 16
    }

    fn set_long(&mut self, at: usize, value: i32) {
        self.set(at, value as i16);
        self.set(at + 2, (value >> 16) as i16);
    }
}

impl St010 {
    pub fn new() -> Box<Self> {
        Box::new(Self {
            tables: Tables::new(),
        })
    }

    pub fn write(&self, map: &mut MemoryMap, address: u32, value: u8) -> bool {
        if address & 0x78_F000 != 0x68_0000 {
            return false;
        }
        let at = address as usize & 0xFFF;
        let ram = &mut map.data[SRAM_AT..SRAM_AT + PAGE];
        ram[at] = value;
        if at == START && value & RUN != 0 {
            let command = ram[COMMAND];
            self.run(command, &mut Words(ram));
            (ram[COMMAND], ram[START]) = (0, 0);
        }
        true
    }

    fn run(&self, command: u8, ram: &mut Words<'_>) {
        match command {
            1 => self.direction(ram),
            2 => sort_drivers(ram),
            3 => {
                let factor = ram.get(4);
                let scaled = [0, 2].map(|at| double_product(ram.get(at), factor));
                ram.set_long(0x10, scaled[0]);
                ram.set_long(0x14, scaled[1]);
            }
            4 => {
                let square = |at| u32::from(ram.get(at).unsigned_abs()).pow(2);
                ram.set(0x10, (square(0) + square(2)).isqrt() as i16);
            }
            5 => self.drive(ram),
            6 => ram.set_long(0x10, double_product(ram.get(0), ram.get(2))),
            7 => self.raster(ram),
            8 => {
                let (x, y, angle) = (ram.get(0), ram.get(2), ram.get(4));
                let (sin, cos) = (self.tables.sin(angle), self.tables.cos(angle));
                ram.set(0x10, product(y, sin).wrapping_add(product(x, cos)));
                ram.set(0x12, product(y, cos).wrapping_sub(product(x, sin)));
            }
            _ => {}
        }
    }

    /// The angle of a vector, with the reduced vector left behind as the chip does.
    fn direction(&self, ram: &mut Words<'_>) {
        let (x, y) = (ram.get(0), ram.get(2));
        let found = self.tables.angle_of(x, y);
        ram.set(0x00, found.along);
        ram.set(0x02, found.across);
        ram.set(0x04, found.quadrant as i16);
        ram.set(0x06, y);
        ram.set(0x10, found.angle as i16);
    }

    /// Matrix entries of a perspective ground plane for 176 lines.
    fn raster(&self, ram: &mut Words<'_>) {
        let angle = ram.get(0);
        let (sin, cos) = (self.tables.sin(angle), self.tables.cos(angle));
        // The chip leaves its table index behind.
        ram.set(0, (angle as u16 >> 8) as i16);
        for (line, &scale) in self.tables.scale.iter().enumerate() {
            let at = line * 2;
            let (c, s) = (product(scale, cos), product(scale, sin));
            ram.set(0x0F0 + at, c);
            ram.set(0x510 + at, c);
            ram.set(0x250 + at, s);
            ram.set(0x3B0 + at, if s == 0 { 0 } else { !s });
        }
    }

    /// One frame of a computer-driven car: steer to the waypoint, choose the speed, move,
    /// and take the next waypoint when this one is reached.
    fn drive(&self, ram: &mut Words<'_>) {
        const TURN: u16 = 0x280;
        const POSITION_BITS: u32 = 0x1FFF_FFFF;
        let target = [ram.get(0xC0), ram.get(0xC2)];
        let position = [ram.get_long(0xC4), ram.get_long(0xC8)];
        let [y, x] = [0, 1].map(|i| target[i].wrapping_sub((position[i] >> 16) as i16));

        let mut heading = ram.get(0xCC) as u16;
        let turn = self.tables.angle_of(y, x).angle.wrapping_sub(heading) as i16;
        let old_speed = ram.get(0xD4) as u16;
        let mut speed = match turn.unsigned_abs() {
            0x8000 => 0x100,
            // Slow down for sharp corners.
            sharp @ 0x1000.. => old_speed.wrapping_sub(sharp >> 4),
            _ => {
                let faster = old_speed.wrapping_add(ram.get(0xD6) as u16);
                faster.min(ram.get(0xD8) as u16)
            }
        };
        if old_speed.abs_diff(speed) > 0x8000 {
            speed = if old_speed < speed { 0 } else { 0xFF00 };
        }
        if turn >= 0x80 || turn == i16::MIN {
            heading = heading.wrapping_add(TURN);
        } else if turn <= -0x80 {
            heading = heading.wrapping_sub(TURN);
        }

        let parts = [
            self.tables.sin(heading as i16),
            self.tables.cos(heading as i16),
        ];
        for (i, part) in parts.into_iter().enumerate() {
            let step = i32::from(speed >> 8) * (i32::from(part >> 5) * 2);
            let moved = position[i].wrapping_sub(step as u32) & POSITION_BITS;
            ram.set_long(0xC4 + i * 4, moved as i32);
        }
        ram.set(0xCC, heading as i16);
        ram.set(0xD4, speed as i16);
        ram.set(0xD2, -1);

        // A waypoint is a gate: narrow along the track, wide across it. The word at $DA
        // says which axis the track follows there.
        let within = |i: usize, reach: i32| {
            let left = (u32::from(target[i] as u16) << 16).wrapping_sub(position[i]) as i32;
            (-reach << 16..(reach - 1) << 16).contains(&left)
        };
        let (along, across) = if ram.get(0xDA) != 0 { (0, 1) } else { (1, 0) };
        if within(along, 8) && within(across, 128) {
            let (next_y, next_x) = (ram.get(0xDE), ram.get(0xE0) & 0x7FFF);
            ram.set(0xC0, next_y);
            ram.set(0xC2, next_x);
            let flags = ram.get(0xDC);
            ram.set(0xDC, flags | 8);
        }
        ram.set(0xDA, 0);
    }
}

fn product(a: i16, b: i16) -> i16 {
    ((i32::from(a) * i32::from(b)) >> 15) as i16
}

fn double_product(a: i16, b: i16) -> i32 {
    (i32::from(a) * i32::from(b)).wrapping_shl(1)
}

/// Sorts places in descending order and keeps the driver numbers next to them.
fn sort_drivers(ram: &mut Words<'_>) {
    const PLACES: usize = 0x40;
    const DRIVERS: usize = 0x80;
    let count = usize::try_from(ram.get(0x24)).unwrap_or(0).min(32);
    for end in (1..count).rev() {
        for at in (0..end).map(|i| i * 2) {
            if ram.get(PLACES + at) < ram.get(PLACES + at + 2) {
                for table in [PLACES, DRIVERS] {
                    let (first, second) = (ram.get(table + at), ram.get(table + at + 2));
                    ram.set(table + at, second);
                    ram.set(table + at + 2, first);
                }
            }
        }
    }
}
