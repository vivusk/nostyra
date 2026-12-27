//! Memory that modules ask for, in steps of 256 bytes.

use super::{error, Side};
use crate::side::MEMORY;

/// Below this the system itself lies.
pub const FIRST: u32 = 0x4_0000;
const STEP: u32 = 256;

mod how {
    pub const LAST: u32 = 1;
    pub const HERE: u32 = 2;
}

impl Side {
    /// The free places and their sizes.
    fn holes(&self) -> Vec<(u32, u32)> {
        let mut holes = Vec::new();
        let mut from = FIRST;
        for &(at, size) in &self.system.blocks {
            if at > from {
                holes.push((from, at - from));
            }
            from = from.max(at + size);
        }
        if from < MEMORY as u32 {
            holes.push((from, MEMORY as u32 - from));
        }
        holes
    }

    /// Gives the place, or zero.
    pub(crate) fn allocate(&mut self, mode: u32, size: u32, place: u32) -> u32 {
        let size = size.clamp(1, MEMORY as u32).next_multiple_of(STEP);
        let holes = self.holes();
        let at = match mode {
            how::LAST => {
                let hole = holes.iter().rev().find(|(_, room)| *room >= size);
                hole.map(|(at, room)| at + room - size)
            }
            how::HERE => {
                let place = place & !(STEP - 1);
                let end = place.saturating_add(size);
                let hole = holes
                    .iter()
                    .find(|(at, room)| *at <= place && end <= at + room);
                hole.map(|_| place)
            }
            _ => {
                let hole = holes.iter().find(|(_, room)| *room >= size);
                hole.map(|(at, _)| *at)
            }
        };
        let Some(at) = at else {
            self.note(|| format!("no memory: {size:X} bytes"));
            return 0;
        };
        let blocks = &mut self.system.blocks;
        let before = blocks.partition_point(|(other, _)| *other < at);
        blocks.insert(before, (at, size));
        at
    }

    pub(crate) fn free(&mut self, at: u32) -> u32 {
        let before = self.system.blocks.len();
        self.system.blocks.retain(|(place, _)| *place != at);
        if self.system.blocks.len() == before {
            error::BAD_BLOCK
        } else {
            0
        }
    }

    pub(crate) fn largest_hole(&self) -> u32 {
        self.holes()
            .iter()
            .map(|(_, size)| *size)
            .max()
            .unwrap_or(0)
    }

    pub(crate) fn all_holes(&self) -> u32 {
        self.holes().iter().map(|(_, size)| *size).sum()
    }

    /// The block around an address.
    pub(crate) fn block_around(&self, at: u32) -> Option<(u32, u32)> {
        let blocks = &self.system.blocks;
        let fits = |(place, size): &&(u32, u32)| (*place..place + size).contains(&at);
        blocks.iter().find(fits).copied()
    }
}
