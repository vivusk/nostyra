//! The sound processor: registers, stacks, and what surrounds one instruction.
//!
//! Written from the "GameCube DSP User's Manual" and from what the games' own sound
//! programs need where it says nothing.

use nostyra_core_kit::state_codec::{StateCodec, StateItem};
use nostyra_core_kit::state_fields;

use super::bus::Bus;

pub const PROGRAM_WORDS: usize = 0x1000;
pub const DATA_WORDS: usize = 0x1000;

/// Bits of the status register.
pub mod status {
    pub const CARRY: u16 = 1 << 0;
    pub const OVERFLOW: u16 = 1 << 1;
    pub const ZERO: u16 = 1 << 2;
    pub const SIGN: u16 = 1 << 3;
    pub const ABOVE_32: u16 = 1 << 4;
    pub const TOP_EQUAL: u16 = 1 << 5;
    pub const LOGIC_ZERO: u16 = 1 << 6;
    pub const OVERFLOWED: u16 = 1 << 7;
    pub const INTERRUPTS: u16 = 1 << 9;
    pub const OUTSIDE_INTERRUPTS: u16 = 1 << 11;
    /// Products are not doubled.
    pub const PLAIN: u16 = 1 << 13;
    pub const WIDE: u16 = 1 << 14;
    pub const UNSIGNED: u16 = 1 << 15;
    pub const ARITHMETIC: u16 = CARRY | OVERFLOW | ZERO | SIGN | ABOVE_32 | TOP_EQUAL;
}

/// Reasons for leaving the program for a moment; the vector is at twice the number.
pub mod exception {
    pub const STACK: u32 = 1;
    pub const RAW_READ_END: u32 = 3;
    pub const RAW_WRITE_END: u32 = 4;
    pub const SAMPLE_END: u32 = 5;
    pub const FROM_CPU: u32 = 7;
}

/// One of the four small stacks. The top is the register a program sees.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Stack {
    pub(super) words: [u16; 8],
    pub(super) depth: u8,
}

impl Stack {
    pub fn top(&self) -> u16 {
        self.words[(self.depth.wrapping_sub(1) & 7) as usize]
    }

    pub fn push(&mut self, word: u16) {
        self.words[(self.depth & 7) as usize] = word;
        self.depth = (self.depth + 1).min(8);
    }

    pub fn pop(&mut self) -> u16 {
        let word = self.top();
        self.depth = self.depth.saturating_sub(1);
        word
    }

    /// What is on it.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn words(&self) -> impl Iterator<Item = u16> + '_ {
        self.words.iter().take(self.depth.into()).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.depth == 0
    }

    fn set_top(&mut self, word: u16) {
        self.words[(self.depth.wrapping_sub(1) & 7) as usize] = word;
    }
}

/// The accumulators have 40 bits; more are never kept.
pub fn wrap40(value: i64) -> i64 {
    value << 24 >> 24
}

/// Everything that decides how a loop goes on.
#[derive(Clone, PartialEq, Default)]
struct Turn {
    pc: u16,
    changes: u64,
    addresses: [[u16; 4]; 3],
    ac: [i64; 2],
    ax: [[u16; 2]; 2],
    product: i64,
    status: u16,
    stacks: [Stack; 4],
}

pub struct Core {
    pub pc: u16,
    pub program: Box<[u16; PROGRAM_WORDS]>,
    pub data: Box<[u16; DATA_WORDS]>,
    pub ar: [u16; 4],
    pub ix: [u16; 4],
    pub wr: [u16; 4],
    pub calls: Stack,
    pub values: Stack,
    pub loop_ends: Stack,
    pub loop_counts: Stack,
    pub ac: [i64; 2],
    /// The lower and the upper halves.
    pub ax_low: [u16; 2],
    pub ax_high: [u16; 2],
    pub product: i64,
    /// The part of the product's middle that a program may write by itself.
    pub product_m2: u16,
    pub page: u16,
    /// The status register without the flags of the last calculation.
    pub modes: u16,
    /// The last result, for the flags. A program rarely looks at them.
    pub result: i64,
    pub result_wide: i64,
    pub carry: bool,
    pub overflow: bool,
    /// Exceptions that wait, a bit each.
    pub pending: u32,
    pub halted: bool,
    /// The program turns in a loop that only waits for the main processor.
    pub waiting: bool,
    /// The end of the last instruction was reached without a jump.
    pub(super) fell_through: bool,
    pub instructions: u64,
    /// Grows with everything that changes outside of the registers.
    pub(super) changes: u64,
    last_turn: Turn,
    /// The program changed, and what was translated of it is not valid any more.
    #[cfg(target_arch = "wasm32")]
    pub(crate) new_program: bool,
    /// Where translated code leaves the cycles that are left.
    #[cfg(target_arch = "wasm32")]
    pub(crate) left: i32,
}

state_fields!(Stack: words, depth);
state_fields!(
    Turn: pc, changes, addresses, ac, ax, product, status, stacks
);

impl StateItem for Core {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.item(&mut self.pc);
        codec.item(&mut *self.program);
        codec.item(&mut *self.data);
        for registers in [&mut self.ar, &mut self.ix, &mut self.wr] {
            codec.item(registers);
        }
        for stack in [
            &mut self.calls,
            &mut self.values,
            &mut self.loop_ends,
            &mut self.loop_counts,
        ] {
            codec.item(stack);
            stack.depth = stack.depth.min(8);
        }
        codec.item(&mut self.ac);
        codec.item(&mut self.ax_low);
        codec.item(&mut self.ax_high);
        codec.item(&mut self.product);
        codec.item(&mut self.product_m2);
        codec.item(&mut self.page);
        codec.item(&mut self.modes);
        codec.item(&mut self.result);
        codec.item(&mut self.result_wide);
        codec.item(&mut self.carry);
        codec.item(&mut self.overflow);
        codec.item(&mut self.pending);
        codec.item(&mut self.halted);
        codec.item(&mut self.changes);
        codec.item(&mut self.last_turn);
        // More than 40 bits only come from a damaged file.
        self.ac = self.ac.map(wrap40);
        self.product = wrap40(self.product);
        self.changes &= u64::MAX >> 1;
        self.page &= 0xFF;
        self.program_changed();
    }
}

impl Default for Core {
    fn default() -> Self {
        Self {
            pc: 0x8000,
            program: Box::new([0; PROGRAM_WORDS]),
            data: Box::new([0; DATA_WORDS]),
            ar: [0; 4],
            ix: [0; 4],
            wr: [0xFFFF; 4],
            calls: Stack::default(),
            values: Stack::default(),
            loop_ends: Stack::default(),
            loop_counts: Stack::default(),
            ac: [0; 2],
            ax_low: [0; 2],
            ax_high: [0; 2],
            product: 0,
            product_m2: 0,
            page: 0xFF,
            modes: status::PLAIN,
            result: 0,
            result_wide: 0,
            carry: false,
            overflow: false,
            pending: 0,
            halted: true,
            waiting: false,
            fell_through: true,
            instructions: 0,
            changes: 0,
            last_turn: Turn::default(),
            #[cfg(target_arch = "wasm32")]
            new_program: true,
            #[cfg(target_arch = "wasm32")]
            left: 0,
        }
    }
}

impl Core {
    /// Starts anew; what is in the memories stays.
    pub fn reset(&mut self, pc: u16) {
        let old = std::mem::take(self);
        #[cfg(target_arch = "wasm32")]
        {
            self.new_program = old.new_program;
        }
        self.program = old.program;
        self.data = old.data;
        self.halted = old.halted;
        self.instructions = old.instructions;
        self.pc = pc;
    }

    /// Something wrote into the program's memory.
    pub(super) fn program_changed(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            self.new_program = true;
        }
    }

    pub fn status(&self) -> u16 {
        use status::*;
        let mut status = self.modes;
        let mut add = |yes: bool, bit: u16| {
            if yes {
                status |= bit;
            }
        };
        add(self.carry, CARRY);
        add(self.overflow, OVERFLOW);
        add(self.is_zero(), ZERO);
        add(self.is_negative(), SIGN);
        add(self.is_above_32(), ABOVE_32);
        add(self.is_top_equal(), TOP_EQUAL);
        status
    }

    pub fn set_status(&mut self, value: u16) {
        use status::*;
        self.modes = value & !ARITHMETIC;
        self.carry = value & CARRY != 0;
        self.overflow = value & OVERFLOW != 0;
        // A result that has these flags.
        self.result = match (value & ZERO != 0, value & SIGN != 0) {
            (true, _) => 0,
            (false, true) => -1 << 31,
            (false, false) => 1 << 31,
        };
        if value & TOP_EQUAL != 0 {
            self.result >>= 2;
        }
        self.result_wide = if value & ABOVE_32 != 0 { 1 << 33 } else { 0 };
    }

    pub fn is_zero(&self) -> bool {
        self.result == 0
    }

    pub fn is_negative(&self) -> bool {
        self.result < 0
    }

    pub fn is_above_32(&self) -> bool {
        self.result_wide != i64::from(self.result_wide as i32)
    }

    pub fn is_top_equal(&self) -> bool {
        self.result >> 31 & 1 == self.result >> 30 & 1
    }

    /// Flags of a result in a whole accumulator.
    pub fn flags(&mut self, result: i64) {
        self.result = result;
        self.result_wide = result;
        self.carry = false;
        self.overflow = false;
    }

    /// Flags of a calculation with the middle of an accumulator.
    pub fn flags_of_middle(&mut self, d: usize) {
        self.result = i64::from((self.ac[d] >> 16) as i16) << 16;
        self.result_wide = self.ac[d];
        self.carry = false;
        self.overflow = false;
    }

    pub fn middle(&self, d: usize) -> u16 {
        (self.ac[d] >> 16) as u16
    }

    /// The middle as other places get it: held to its range in the 40-bit mode.
    pub fn middle_held(&self, d: usize) -> u16 {
        let value = self.ac[d];
        if self.modes & status::WIDE != 0 && value != i64::from(value as i32) {
            return if value > 0 { 0x7FFF } else { 0x8000 };
        }
        (value >> 16) as u16
    }

    /// Changes the middle alone.
    pub fn put_middle(&mut self, d: usize, value: u16) {
        self.ac[d] = self.ac[d] & !0xFFFF_0000 | i64::from(value) << 16;
    }

    /// A load into the middle: in the 40-bit mode it fills the whole accumulator.
    pub fn load_middle(&mut self, d: usize, value: u16) {
        if self.modes & status::WIDE != 0 {
            self.ac[d] = i64::from(value as i16) << 16;
        } else {
            self.put_middle(d, value);
        }
    }

    pub fn put_low(&mut self, d: usize, value: u16) {
        self.ac[d] = self.ac[d] & !0xFFFF | i64::from(value);
    }

    /// The product's upper middle word and its top, as if they were not split.
    fn product_m1(&self) -> i64 {
        (self.product >> 16 & 0xFFFF) - i64::from(self.product_m2)
    }

    pub fn read_register(&mut self, number: usize) -> u16 {
        self.get_register(number)
    }

    /// The same, for where the number is known.
    #[inline(always)]
    pub(super) fn get_register(&mut self, number: usize) -> u16 {
        match number {
            0..=3 => self.ar[number],
            4..=7 => self.ix[number - 4],
            8..=11 => self.wr[number - 8],
            12 => self.calls.pop(),
            13 => self.values.pop(),
            14 => self.loop_ends.pop(),
            15 => self.loop_counts.pop(),
            16 | 17 => (self.ac[number - 16] >> 32) as i8 as u16,
            18 => self.page,
            19 => self.status(),
            20 => self.product as u16,
            21 => self.product_m1() as u16,
            22 => {
                let borrowed = i64::from(self.product_m1() < 0);
                ((self.product >> 32) - borrowed) as u16 & 0xFF
            }
            23 => self.product_m2,
            24 | 25 => self.ax_low[number - 24],
            26 | 27 => self.ax_high[number - 26],
            28 | 29 => self.ac[number - 28] as u16,
            _ => self.middle_held(number & 1),
        }
    }

    pub fn write_register(&mut self, number: usize, value: u16) {
        self.put_register(number, value);
    }

    /// The same, for where the number is known.
    #[inline(always)]
    pub(super) fn put_register(&mut self, number: usize, value: u16) {
        let word = i64::from(value);
        match number {
            0..=3 => self.ar[number] = value,
            4..=7 => self.ix[number - 4] = value,
            8..=11 => self.wr[number - 8] = value,
            12 => self.calls.push(value),
            13 => self.values.push(value),
            14 => self.loop_ends.push(value),
            15 => self.loop_counts.push(value),
            16 | 17 => {
                let d = number - 16;
                self.ac[d] = i64::from(value as i8) << 32 | self.ac[d] & 0xFFFF_FFFF;
            }
            18 => self.page = value & 0xFF,
            19 => self.set_status(value),
            20..=23 => {
                let mut parts = [20, 21, 22, 23].map(|n| i64::from(self.read_register(n)));
                parts[number - 20] = word;
                let [low, m1, high, m2] = parts;
                self.product = wrap40((high << 32) + ((m1 + m2) << 16) + low);
                self.product_m2 = m2 as u16;
            }
            24 | 25 => self.ax_low[number - 24] = value,
            26 | 27 => self.ax_high[number - 26] = value,
            28 | 29 => self.put_low(number - 28, value),
            _ => self.load_middle(number & 1, value),
        }
    }

    /// Moves an address register. Its ring has `wr + 1` words and ends where the next
    /// power of two would begin: the games keep one of 160 words at 0x0A60 to 0x0AFF.
    pub fn step(&mut self, n: usize, by: i16) {
        let (at, size) = (self.ar[n], u32::from(self.wr[n]) + 1);
        if size == 0x1_0000 {
            self.ar[n] = at.wrapping_add(by as u16);
            return;
        }
        let block = size.next_power_of_two().max(2);
        let place = i32::from(at) & (block as i32 - 1);
        let mut next = place + i32::from(by);
        if by > 0 && next >= block as i32 {
            next -= size as i32;
        } else if by < 0 && next < (block - size) as i32 {
            next += size as i32;
        }
        self.ar[n] = at.wrapping_add((next - place) as u16);
    }

    pub fn step_by_index(&mut self, n: usize) {
        self.step(n, self.ix[n] as i16);
    }

    pub fn condition(&self, code: u16) -> bool {
        let less = self.is_negative() != self.overflow;
        let logic_zero = self.modes & status::LOGIC_ZERO != 0;
        let small = (self.is_above_32() || self.is_top_equal()) && !self.is_zero();
        match code & 15 {
            0 => !less,
            1 => less,
            2 => !less && !self.is_zero(),
            3 => less || self.is_zero(),
            4 => !self.is_zero(),
            5 => self.is_zero(),
            6 => !self.carry,
            7 => self.carry,
            8 => !self.is_above_32(),
            9 => self.is_above_32(),
            10 => small,
            11 => !small,
            12 => !logic_zero,
            13 => logic_zero,
            14 => self.overflow,
            _ => true,
        }
    }

    pub fn fetch(&mut self) -> u16 {
        let word = self.program_word(self.pc);
        self.pc = self.pc.wrapping_add(1);
        word
    }

    pub fn program_word(&self, at: u16) -> u16 {
        self.program.get(at as usize).copied().unwrap_or(0)
    }

    fn take_exceptions(&mut self) {
        for number in 1..8 {
            if self.pending & 1 << number == 0 {
                continue;
            }
            let needed = if number == exception::FROM_CPU {
                status::OUTSIDE_INTERRUPTS
            } else {
                status::INTERRUPTS
            };
            if self.modes & needed != 0 {
                self.pending &= !(1 << number);
                self.calls.push(self.pc);
                self.values.push(self.status());
                self.pc = number as u16 * 2;
                self.waiting = false;
                return;
            }
        }
    }

    /// Runs for a number of cycles, one an instruction, and gives how many it went too
    /// far. While the program waits, the time passes at once.
    pub fn run(&mut self, bus: &mut Bus, cycles: i64) -> i64 {
        let mut left = cycles;
        self.begin();
        while left > 0 && !self.halted {
            let Some(passed) = self.next(bus) else {
                break;
            };
            left -= passed;
        }
        (-left).max(0)
    }

    pub(super) fn begin(&mut self) {
        self.waiting = false;
        // Something may have changed outside.
        self.changes += 1;
    }

    /// Runs an instruction, or a piece of the built-in program. Gives the cycles, or
    /// nothing if the program waits.
    #[inline(always)]
    pub(super) fn next(&mut self, bus: &mut Bus) -> Option<i64> {
        if self.pending != 0 {
            self.take_exceptions();
        }
        if self.waiting {
            return None;
        }
        if self.pc >= 0x8000 {
            return Some(self.run_rom(bus));
        }
        self.instructions += 1;
        let code = self.fetch();
        self.fell_through = true;
        let more = self.do_code(bus, code);
        if self.fell_through && !self.loop_ends.is_empty() {
            self.look_for_loop_end();
        }
        Some(1 + more)
    }

    /// A loop that comes back with nothing changed only waits for the main processor.
    pub(super) fn look_for_waiting(&mut self) {
        let turn = Turn {
            pc: self.pc,
            changes: self.changes,
            addresses: [self.ar, self.ix, self.wr],
            ac: self.ac,
            ax: [self.ax_low, self.ax_high],
            product: self.product,
            status: self.status(),
            stacks: [self.calls, self.values, self.loop_ends, self.loop_counts],
        };
        self.waiting = turn == self.last_turn;
        self.last_turn = turn;
    }

    fn look_for_loop_end(&mut self) {
        if self.pc.wrapping_sub(1) != self.loop_ends.top() {
            return;
        }
        let count = self.loop_counts.top().wrapping_sub(1);
        if count != 0 {
            self.loop_counts.set_top(count);
            self.pc = self.calls.top();
        } else {
            self.calls.pop();
            self.loop_ends.pop();
            self.loop_counts.pop();
        }
    }
}
