//! The sound chip. So far only its memory, its registers and the calendar: nothing is heard,
//! and its own processor does not run yet.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::bus::{Bus, CLOCK};
use crate::memory::zeroed;

pub const SOUND_RAM: usize = 2 << 20;
const REGISTERS: usize = 0x1_0000 / 4;
/// Seconds from 1950 to the start of the machine's clock, a day in 2026.
const FIRST_DAY: u32 = 2_398_377_600;

pub struct Aica {
    pub ram: Box<[u8; SOUND_RAM]>,
    registers: Box<[u32; REGISTERS]>,
    calendar: u32,
    calendar_since: u64,
}

impl StateItem for Aica {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(&mut self.ram[..]);
        codec.item(&mut *self.registers);
        codec.item(&mut self.calendar);
        codec.item(&mut self.calendar_since);
    }
}

impl Aica {
    pub fn new() -> Self {
        Self {
            ram: zeroed!(u8, SOUND_RAM),
            registers: zeroed!(u32, REGISTERS),
            calendar: FIRST_DAY,
            calendar_since: 0,
        }
    }

    /// Brings the chip to this time.
    pub fn catch_up(&mut self, _now: u64) {}

    pub fn read(&mut self, offset: u32, _now: u64) -> u32 {
        self.registers[offset as usize / 4 % REGISTERS] >> (8 * (offset & 3))
    }

    pub fn write(&mut self, offset: u32, value: u32, _now: u64) {
        self.registers[offset as usize / 4 % REGISTERS] = value & 0xFFFF;
    }

    fn seconds(&self, now: u64) -> u32 {
        let passed = now.saturating_sub(self.calendar_since) / CLOCK;
        self.calendar.wrapping_add(passed as u32)
    }

    pub fn read_calendar(&mut self, offset: u32, now: u64) -> u32 {
        match offset & 12 {
            0 => self.seconds(now) >> 16,
            4 => self.seconds(now) & 0xFFFF,
            _ => 0,
        }
    }

    pub fn write_calendar(&mut self, offset: u32, value: u32, now: u64) {
        let seconds = self.seconds(now);
        self.calendar = match offset & 12 {
            0 => value << 16 | seconds & 0xFFFF,
            4 => seconds & 0xFFFF_0000 | value & 0xFFFF,
            _ => return,
        };
        self.calendar_since = now;
    }

    pub fn read_memory(&self, place: u32, size: u32) -> u32 {
        (0..size as usize).fold(0, |value, i| {
            value | u32::from(self.ram[(place as usize + i) % SOUND_RAM]) << (8 * i)
        })
    }

    pub fn write_memory(&mut self, place: u32, size: u32, value: u32) {
        for i in 0..size as usize {
            self.ram[(place as usize + i) % SOUND_RAM] = (value >> (8 * i)) as u8;
        }
    }
}

impl Bus {
    /// The chip may want something from the main processor.
    pub fn after_sound(&mut self) {}
}
