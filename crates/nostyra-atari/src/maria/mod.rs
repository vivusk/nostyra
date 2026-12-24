//! MARIA, the 7800's picture chip.
//!
//! A picture is a list of zones, each with a list of objects. For every line the chip fetches
//! the pixels of all objects while the line before is on the screen.

mod display;
mod dma;
#[cfg(test)]
mod dma_tests;

use crate::cart7800::Memory;
use display::Display;

pub use display::{HEIGHT, WIDTH};
use dma::cost;
pub use dma::Zone;

/// Clocks in a line, when in it the fetching begins, and when the picture.
pub const LINE: i32 = 454;
pub const FETCH: i32 = 28;
const PICTURE: i32 = 134;

/// Bits of CTRL.
const GRAY: u8 = 0x80;
const FETCHING: u8 = 0x60;
const FETCHES: u8 = 0x40;
const WIDE_CHARACTERS: u8 = 0x10;
const OPAQUE: u8 = 0x04;
const READ_MODE: u8 = 0x03;

/// Registers between the colours, which come from $20 on.
mod register {
    pub const ZONES_HIGH: u16 = 0x2C;
    pub const ZONES_LOW: u16 = 0x30;
    pub const CHARACTERS: u16 = 0x34;
    pub const CONTROL: u16 = 0x3C;
}

pub struct Maria {
    /// The background, and three colours for each palette. The places between are not used.
    pub colors: [u8; 32],
    /// Where the list of zones is, and the entry of the next one.
    pub zones: u16,
    pub next_zone: u16,
    pub zone: Zone,
    pub display: Display,
    /// Draw this frame.
    pub render: bool,
}

impl Maria {
    pub fn new() -> Self {
        Self {
            colors: [0; 32],
            zones: 0,
            next_zone: 0,
            zone: Zone::default(),
            display: Display::new(),
            render: true,
        }
    }

    pub fn write(&mut self, address: u16, value: u8, time: i32) {
        match address & 0x3F {
            register::ZONES_HIGH => self.zones = self.zones & 0xFF | u16::from(value) << 8,
            register::ZONES_LOW => self.zones = self.zones & 0xFF00 | u16::from(value),
            register::CHARACTERS => self.zone.characters = value,
            register::CONTROL => {
                self.catch_up(time);
                self.zone.control = value;
            }
            // The one at $38 does nothing.
            color @ 0x20..=0x3F if color & 3 != 0 || color == 0x20 => {
                let color = usize::from(color & 0x1F);
                if self.colors[color] != value {
                    self.catch_up(time);
                    self.colors[color] = value;
                }
            }
            _ => {}
        }
    }

    fn catch_up(&mut self, time: i32) {
        if self.render {
            self.display.catch_up(time, &self.colors, self.zone.control);
        }
    }

    fn is_fetching(&self) -> bool {
        self.zone.control & FETCHING == FETCHES
    }

    /// The first zone comes next. Returns the same as `next_line`: a chip that fetches nothing
    /// takes no time and asks for no interrupt either.
    pub fn begin_picture(&mut self, memory: &Memory) -> (i32, bool) {
        self.next_zone = self.zones;
        let interrupts = self.begin_zone(memory);
        if self.is_fetching() {
            (cost::BEGIN_PICTURE, interrupts)
        } else {
            (0, false)
        }
    }

    fn begin_zone(&mut self, memory: &Memory) -> bool {
        let [mode, high, low, _] = memory.read_four(self.next_zone).to_le_bytes();
        self.next_zone = self.next_zone.wrapping_add(3);
        self.zone.list = u16::from_be_bytes([high, low]);
        self.zone.lines_left = mode & 0xF;
        self.zone.holes = mode & 0x60;
        mode & 0x80 != 0
    }

    /// Line `line` of the frame begins, and `left` lines of the picture come after it. Returns
    /// for how long the processor stands still, and whether it is to be interrupted then.
    pub fn next_line(&mut self, memory: &Memory, line: i32, left: i32) -> (i32, bool) {
        if self.render {
            self.display
                .next_line(line, &self.colors, self.zone.control);
            self.display.fetched.fill(0);
        }
        if left <= 0 || !self.is_fetching() {
            return (0, false);
        }
        let shows = self.render && self.display.shows(line + 1);
        let clocks = self
            .zone
            .fetch(memory, shows.then_some(&mut *self.display.fetched));
        if left == 1 {
            // No zone comes after the picture. Lists end here, and what follows in memory may
            // look like one that wants an interrupt (Asteroids).
            (clocks, false)
        } else if self.zone.lines_left == 0 {
            (clocks, self.begin_zone(memory))
        } else {
            self.zone.lines_left -= 1;
            (clocks, false)
        }
    }
}
