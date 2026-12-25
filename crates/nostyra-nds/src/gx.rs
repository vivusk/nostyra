//! The geometry engine: its FIFO and registers. `gx_commands` does what the commands say.

use nostyra_core_kit::state_fields;

use crate::console::{Console, ARM9};
use crate::gx_light::Light;
use crate::gx_matrix::{Matrices, Matrix};
use crate::gx_polygon::{Assembly, Lists};

/// More than the FIFO's 256 and the pipe's 4: what one instruction or DMA block brings on
/// top. A power of two.
const ENTRIES: usize = 2048;
const PIPE: usize = 4;
const FULL: usize = 256;
const HALF: usize = 128;
const NEVER: u64 = u64::MAX;
/// The most words one block transfer of the processor writes, each with four commands.
const MARGIN: usize = 1024;

/// Number of parameters of each command.
pub const PARAMETERS: [u8; 128] = {
    let mut table = [0; 128];
    let one = [
        0x10, 0x12, 0x13, 0x14, 0x20, 0x21, 0x22, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x2B,
        0x30, 0x31, 0x32, 0x33, 0x40, 0x50, 0x60, 0x72,
    ];
    let mut i = 0;
    while i < one.len() {
        table[one[i]] = 1;
        i += 1;
    }
    table[0x16] = 16;
    table[0x17] = 12;
    table[0x18] = 16;
    table[0x19] = 12;
    table[0x1A] = 9;
    table[0x1B] = 3;
    table[0x1C] = 3;
    table[0x23] = 2;
    table[0x34] = 32;
    table[0x70] = 3;
    table[0x71] = 2;
    table
};

/// Time of each command, in cycles of 33 MHz.
pub const TIMES: [u16; 128] = {
    let mut table = [1; 128];
    let given: [(usize, u16); 27] = [
        (0x11, 17),
        (0x12, 36),
        (0x13, 17),
        (0x14, 36),
        (0x15, 19),
        (0x16, 34),
        (0x17, 30),
        (0x18, 35),
        (0x19, 31),
        (0x1A, 28),
        (0x1B, 22),
        (0x1C, 22),
        (0x21, 9),
        (0x23, 9),
        (0x24, 8),
        (0x25, 8),
        (0x26, 8),
        (0x27, 8),
        (0x28, 8),
        (0x30, 4),
        (0x31, 4),
        (0x32, 6),
        (0x34, 32),
        (0x70, 103),
        (0x71, 9),
        (0x72, 5),
        (0x50, 1),
    ];
    let mut i = 0;
    while i < given.len() {
        table[given[i].0] = given[i].1;
        i += 1;
    }
    table
};

pub struct Gx {
    commands: [u8; ENTRIES],
    values: [u32; ENTRIES],
    first: u32,
    count: u32,
    /// Commands of the last packed word that still wait for parameters, and how many
    /// parameters the lowest one needs.
    packed: u32,
    needs: u32,
    /// When the engine has finished what it has started.
    pub(crate) time: u64,
    /// It waits for the next picture to begin.
    pub(crate) swaps: bool,
    pub(crate) swap_flags: u32,
    /// Bits 30 and 31 of GXSTAT.
    interrupt: u32,
    /// When somebody has to look again.
    pub due: u64,
    pub(crate) matrices: Matrices,
    pub(crate) light: Light,
    pub(crate) assembly: Assembly,
    pub(crate) lists: Lists,
    /// Results of the tests.
    /// Entries of the FIFO that belong to tests, whose results are not there yet.
    tests: u32,
    pub(crate) box_is_visible: bool,
    pub(crate) position: [i32; 4],
    pub(crate) vector: [i16; 4],
}

state_fields!(Gx: commands, values, first, count, packed, needs, time, swaps, swap_flags, interrupt,
    due, matrices, light, assembly, lists, tests, box_is_visible, position, vector);

/// BOX_TEST, POS_TEST and VEC_TEST.
fn is_test(command: u8) -> bool {
    matches!(command & 127, 0x70..=0x72)
}

impl Gx {
    pub fn new() -> Self {
        Self {
            commands: [0; ENTRIES],
            values: [0; ENTRIES],
            first: 0,
            count: 0,
            packed: 0,
            needs: 0,
            time: 0,
            swaps: false,
            swap_flags: 0,
            interrupt: 0,
            due: NEVER,
            matrices: Matrices::default(),
            light: Light::default(),
            assembly: Assembly::default(),
            lists: Lists::new(),
            tests: 0,
            box_is_visible: false,
            position: [0; 4],
            vector: [0; 4],
        }
    }

    /// The command that comes next, if all of its parameters are there.
    #[inline(always)]
    fn ready(&self) -> Option<u8> {
        let command = self.commands[self.first as usize % ENTRIES] & 127;
        let needed = u32::from(PARAMETERS[usize::from(command)]).max(1);
        (self.count >= needed).then_some(command)
    }

    fn push(&mut self, command: u8, value: u32, now: u64) {
        if self.time <= now {
            // The engine has been idle, or has just finished something.
            self.catch_up(now);
        }
        let was_ready = self.ready().is_some();
        let at = (self.first + self.count) as usize % ENTRIES;
        self.commands[at] = command;
        self.values[at] = value;
        self.count = (self.count + 1).min(ENTRIES as u32);
        self.tests += u32::from(is_test(command));
        if !was_ready && self.ready().is_some() {
            self.time = self.time.max(now);
        }
    }

    /// A word for GXFIFO.
    fn push_packed(&mut self, value: u32, now: u64) {
        if self.needs == 0 {
            self.packed = value;
        } else {
            self.push(self.packed as u8, value, now);
            self.needs -= 1;
            if self.needs != 0 {
                return;
            }
            self.packed >>= 8;
        }
        while self.packed != 0 {
            let command = self.packed as u8;
            let parameters = PARAMETERS[usize::from(command & 127)];
            if parameters != 0 && command < 128 {
                self.needs = parameters.into();
                return;
            }
            if matches!(command, 0x11 | 0x15 | 0x41) {
                self.push(command, 0, now);
            }
            self.packed >>= 8;
        }
    }

    /// Does everything that the engine has started by now.
    pub fn catch_up(&mut self, now: u64) {
        while self.time <= now && !self.swaps {
            let Some(command) = self.ready() else {
                return;
            };
            let count = usize::from(PARAMETERS[usize::from(command)]).max(1);
            let first = self.first as usize;
            let parameters: [u32; 32] = if count == 1 {
                let mut only = [0; 32];
                only[0] = self.values[first % ENTRIES];
                only
            } else {
                std::array::from_fn(|i| {
                    if i < count {
                        self.values[(first + i) % ENTRIES]
                    } else {
                        0
                    }
                })
            };
            self.first = ((first + count) % ENTRIES) as u32;
            self.count -= count as u32;
            if is_test(command) {
                self.tests = self.tests.saturating_sub(count as u32);
            }
            self.time += 2 * u64::from(self.run(command, &parameters));
        }
    }

    /// Entries in the FIFO behind the pipe.
    fn level(&self) -> usize {
        (self.count as usize).saturating_sub(PIPE)
    }

    pub fn has_room(&self) -> bool {
        self.level() < FULL
    }

    pub fn wants_data(&self) -> bool {
        self.level() < HALF
    }

    pub fn wants_interrupt(&self) -> bool {
        match self.interrupt {
            1 => self.level() < HALF,
            2 => self.level() == 0,
            _ => false,
        }
    }

    /// Works out when somebody has to look again.
    pub fn plan(&mut self, now: u64, somebody_waits: bool) {
        self.due = NEVER;
        let wanted = match self.interrupt {
            _ if somebody_waits => HALF - 1,
            1 if !self.wants_interrupt() => HALF - 1,
            2 if !self.wants_interrupt() => 0,
            _ => return,
        };
        if self.swaps || self.ready().is_none() {
            return;
        }
        // Until enough entries are gone.
        let mut time = self.time.max(now);
        let mut left = self.level().saturating_sub(wanted) as u32;
        let mut at = self.first as usize;
        while left != 0 {
            let command = usize::from(self.commands[at % ENTRIES] & 127);
            let count = u32::from(PARAMETERS[command]).max(1);
            time += 2 * u64::from(TIMES[command]);
            left = left.saturating_sub(count);
            at += count as usize;
        }
        self.due = time.max(now + 16);
    }

    /// The picture is over: finished polygons go to the renderer.
    pub fn vblank(&mut self, now: u64) {
        if self.swaps {
            self.swaps = false;
            self.lists.swap(self.swap_flags);
            self.time = now + 2 * 392;
        }
    }

    pub fn finished(&self) -> &Lists {
        &self.lists
    }

    pub fn set_dot_depth(&mut self, value: u32) {
        self.assembly.dot_depth = value & 0x7FFF;
    }

    /// GXSTAT, RAM_COUNT, and results.
    pub fn read(&mut self, offset: u32) -> u32 {
        let index = (offset >> 2 & 15) as usize;
        match offset {
            0x600 => {
                let level = self.level().min(FULL) as u32;
                let is_busy = self.count != 0 && self.ready().is_some() || self.swaps;
                u32::from(self.tests != 0)
                    | u32::from(self.box_is_visible) << 1
                    | self.matrices.status()
                    | level << 16
                    | u32::from(level < HALF as u32) << 25
                    | u32::from(level == 0) << 26
                    | u32::from(is_busy) << 27
                    | self.interrupt << 30
            }
            0x604 => self.lists.counts(),
            0x620..=0x62F => self.position[index & 3] as u32,
            0x630..=0x637 => {
                let at = index % 4 * 2 % 4;
                u32::from(self.vector[at] as u16) | u32::from(self.vector[at + 1] as u16) << 16
            }
            0x640..=0x67F => self.matrices.clip().0[index] as u32,
            0x680..=0x6A3 => {
                let index = (offset - 0x680) as usize / 4;
                let Matrix(m) = self.matrices.direction;
                m[index / 3 * 4 + index % 3] as u32
            }
            _ => 0,
        }
    }

    pub fn write_status(&mut self, value: u32, mask: u32) {
        if value & mask & 1 << 15 != 0 {
            self.matrices.clear_error();
        }
        if mask >> 30 != 0 {
            self.interrupt = value >> 30;
        }
    }

    /// Brings values of a damaged state back into reach.
    pub fn repair(&mut self, now: u64) {
        self.first %= ENTRIES as u32;
        self.count = self.count.min(ENTRIES as u32);
        self.needs = self.needs.min(32);
        self.time = self.time.min(now + (1 << 24));
        self.interrupt &= 3;
        self.due = self.due.max(now);
        self.matrices.repair();
        self.assembly.repair();
        self.lists.repair();
    }
}

impl Console {
    /// A write to a port of the geometry engine.
    pub(crate) fn write_gx(&mut self, offset: u32, value: u32, now: u64) {
        if offset < 0x440 {
            self.gx.push_packed(value, now);
        } else {
            let command = (offset >> 2 & 0x7F) as u8;
            if PARAMETERS[usize::from(command)] != 0 || matches!(command, 0x11 | 0x15 | 0x41) {
                self.gx.push(command, value, now);
            }
        }
        if !self.gx.has_room() {
            self.gx.catch_up(now);
            if !self.gx.has_room() {
                let core = &mut self.cores[ARM9];
                core.stalled = true;
                core.waits = true;
                self.attend_gx_soon(ARM9, now);
            }
        }
        // Its interrupt is due again once this has been worked off.
        if self.gx.interrupt != 0 && self.gx.due == NEVER && !self.gx.wants_interrupt() {
            self.attend_gx_soon(ARM9, now);
        }
        debug_assert!(self.gx.count as usize <= ENTRIES - MARGIN / 2);
    }

    /// Plans anew when the FIFO needs attention.
    pub(crate) fn attend_gx_soon(&mut self, side: usize, now: u64) {
        self.gx.due = now;
        self.expect(side, now);
        self.end_turn(side);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_of_waiting_tests_are_not_ready() {
        let mut gx = Gx::new();
        // A box in the middle of the view, then one far away, each with a command before it.
        let boxes = [
            [0, 0x0100 << 16, 0x0100_0100],
            [0x7000, 0x0100 << 16, 0x0100_0100],
        ];
        for corners in boxes {
            gx.push(0x15, 0, 0);
            for value in corners {
                gx.push(0x70, value, 0);
            }
        }
        assert_eq!(gx.read(0x600) & 1, 1);
        let mut seen = Vec::new();
        for now in 0..2000 {
            let before = gx.tests;
            gx.catch_up(now);
            if gx.tests != before {
                seen.push((gx.read(0x600) & 1, gx.box_is_visible));
            }
        }
        assert_eq!(seen, [(1, true), (0, false)]);
    }
}
