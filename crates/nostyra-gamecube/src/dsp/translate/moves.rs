//! Control, moves and constants, and what goes on beside calculations.

use super::super::core::{status, PROGRAM_WORDS};
use super::super::execute::is_long;
use super::block::{
    Block, Goal, AC, AX_LOW, CALLS, CARRY, LOOP_COUNTS, LOOP_ENDS, MODES, OVERFLOW, PAGE, RESULT,
    RESULT_WIDE, WR,
};
use super::TURN;
use crate::jit::wasm::asm::{op, Access, Hint, Kind, Local, CPU as CORE, PC, SLICE as LEFT};

/// The modes that translated code cares about.
const LOOKED_AT: u16 = status::PLAIN | status::WIDE | status::UNSIGNED;
const DATA_END: u32 = 0x1000;
const FILTERS_END: u32 = 0x1800;

/// Whether a register can be read and written here. The others are the status and the
/// product's parts, and the ends of loops for writing.
fn readable(register: u16) -> bool {
    !matches!(register, 19..=23)
}

fn writable(register: u16) -> bool {
    !matches!(register, 14 | 19..=23)
}

/// Whether translated code does this instruction. `false` leaves it to the interpreter.
fn is_known(code: u16) -> bool {
    let register = code & 31;
    let counts = readable(register) && !matches!(register, 12..=15);
    match code {
        0x0000 | 0x0004..=0x001F => true,
        0x0040..=0x005F | 0x0060..=0x007F => counts,
        0x0080..=0x009F | 0x00C0..=0x00DF => writable(register),
        0x00E0..=0x00FF => readable(register),
        0x0200..=0x03FF => match code & 0xFF {
            0x00 | 0x20 | 0x40 | 0x60 | 0x80 | 0xA0 | 0xC0 | 0x10..=0x1F => true,
            low => matches!(low & 0xF0, 0x70 | 0x90 | 0xB0 | 0xD0),
        },
        0x0400..=0x0FFF => true,
        0x1000..=0x17FF => true,
        0x1800..=0x19FF => writable(register),
        0x1A00..=0x1BFF => readable(register),
        0x1C00..=0x1FFF => readable(register) && writable(code >> 5 & 31),
        0x2000.. => true,
        _ => false,
    }
}

/// Whether an instruction can be repeated here: it has one word and goes nowhere.
fn is_repeatable(code: u16) -> bool {
    let moves = matches!(code, 0x0004..=0x001F | 0x1800..=0x7FFF | 0x9000..);
    // Those that begin with 8 may change modes.
    (moves || matches!(code >> 8, 0x81 | 0x89)) && is_known(code)
}

/// Loads that reach their registers after the calculation.
type Loaded = [Option<usize>; 2];

impl Block<'_> {
    /// Gives whether the block goes on after it.
    pub(super) fn instruction(&mut self, code: u16) -> bool {
        if !is_known(code) {
            self.lend();
            return false;
        }
        match code >> 12 {
            0 => {
                if !self.control(code) {
                    return false;
                }
            }
            1 => {
                if !self.constants_and_moves(code) {
                    return false;
                }
            }
            _ => self.plain(code),
        }
        if !std::mem::take(&mut self.just_started) {
            self.look_for_loop_end(self.pc);
        }
        true
    }

    /// An instruction of one word that only goes on after itself.
    fn plain(&mut self, code: u16) {
        match code >> 12 {
            0 => self.step_by_code(code),
            1 => self.move_or_access(code),
            2 => {
                let at = self.spare.at[0];
                self.get(PAGE);
                self.asm.with(8, op::I32_SHL);
                self.asm.with((code & 0xFF).into(), op::I32_OR);
                self.asm.set(at);
                if code & 0x0800 == 0 {
                    self.load(at, 0);
                    self.finish([Some(0x18 + usize::from(code >> 8 & 7)), None]);
                } else {
                    let from = if code & 0x0400 != 0 {
                        0x1C + (code >> 8 & 3)
                    } else {
                        0x10 + (code >> 8 & 1)
                    };
                    self.read_register(from.into());
                    self.asm.set(self.spare.loaded[0]);
                    self.store(at, 0);
                }
                self.look_at_stop();
            }
            3 => {
                let (loaded, reaches) = self.beside(code & 0x7F);
                self.logic(code);
                self.after(loaded, reaches);
            }
            _ => {
                let (loaded, reaches) = self.beside(code & 0xFF);
                self.calculate(code);
                self.after(loaded, reaches);
            }
        }
    }

    fn after(&mut self, loaded: Loaded, reaches: bool) {
        self.finish(loaded);
        if reaches {
            self.look_at_stop();
        }
    }

    /// Leaves after this instruction if a device wanted that.
    fn look_at_stop(&mut self) {
        // A repeated instruction does it after the last round.
        if self.round_of_one {
            return;
        }
        self.asm.get(self.stop);
        self.asm.if_(Hint::Seldom, None);
        self.look_for_loop_end(self.pc);
        self.end_here(Goal::Known(self.pc));
        self.asm.end();
    }

    // Registers by their numbers.

    /// Puts a register's value on the stack, as an instruction reads it.
    fn read_register(&mut self, number: usize) {
        match number {
            0..=11 => self.get(number),
            12..=15 => self.pop(number),
            16 | 17 => {
                self.get(AC + number - 16);
                self.asm.i64(32);
                self.asm.ops(&[op::I64_SHR_S, op::I32_WRAP]);
                self.asm.with(0xFFFF, op::I32_AND);
            }
            18 => self.get(PAGE),
            24..=27 => self.get(AX_LOW + number - 24),
            28 | 29 => {
                self.get(AC + number - 28);
                self.asm.op(op::I32_WRAP);
                self.asm.with(0xFFFF, op::I32_AND);
            }
            _ => self.middle_held(number & 1),
        }
    }

    /// Writes the variable `value` into a register.
    fn write_register(&mut self, number: usize, value: Local) {
        match number {
            0..=11 => {
                self.asm.get(value);
                self.set(number);
            }
            12..=15 => self.push(number, |block| block.asm.get(value)),
            16 | 17 => {
                let ac = AC + number - 16;
                self.asm.get(value);
                self.asm.ops(&[op::I32_EXTEND8, op::I64_EXTEND_S]);
                self.asm.i64(32);
                self.asm.op(op::I64_SHL);
                self.masked(ac, 0xFFFF_FFFF);
                self.asm.op(op::I64_OR);
                self.set(ac);
            }
            18 => {
                self.asm.get(value);
                self.asm.with(0xFF, op::I32_AND);
                self.set(PAGE);
            }
            24..=27 => {
                self.asm.get(value);
                self.set(AX_LOW + number - 24);
            }
            28 | 29 => {
                let ac = AC + number - 28;
                self.masked(ac, !0xFFFF);
                self.asm.get(value);
                self.asm.ops(&[op::I64_EXTEND_U, op::I64_OR]);
                self.set(ac);
            }
            _ => self.load_middle(number & 1, value),
        }
    }

    /// Puts a part of an accumulator on the stack.
    pub(super) fn masked(&mut self, register: usize, mask: u64) {
        self.get(register);
        self.asm.i64(mask);
        self.asm.op(op::I64_AND);
    }

    /// Does `yes` or `no` by a bit of the modes; each leaves a value of a kind.
    pub(super) fn by_mode(
        &mut self,
        bit: u16,
        kind: Kind,
        yes: impl FnOnce(&mut Self),
        no: impl FnOnce(&mut Self),
    ) {
        let (known, value) = self.known_modes;
        if known & bit != 0 {
            return if value & bit != 0 {
                yes(self)
            } else {
                no(self)
            };
        }
        self.get(MODES);
        self.asm.with(bit.into(), op::I32_AND);
        self.asm.if_(Hint::None, Some(kind));
        yes(self);
        self.asm.else_();
        no(self);
        self.asm.end();
    }

    /// See `Core::middle_held`.
    fn middle_held(&mut self, d: usize) {
        self.by_mode(
            status::WIDE,
            Kind::I32,
            |block| {
                block.asm.i32(0x7FFF);
                block.asm.i32(0x8000);
                block.get(AC + d);
                block.asm.i64(0);
                block.asm.ops(&[op::I64_GT_S, op::SELECT]);
                block.middle(d);
                block.get(AC + d);
                block.get(AC + d);
                block.asm.ops(&[op::I32_WRAP, op::I64_EXTEND_S]);
                block.asm.ops(&[op::I64_NE, op::SELECT]);
            },
            |block| block.middle(d),
        );
    }

    fn load_middle(&mut self, d: usize, value: Local) {
        self.by_mode(
            status::WIDE,
            Kind::I64,
            |block| {
                block.asm.get(value);
                block.asm.ops(&[op::I32_EXTEND16, op::I64_EXTEND_S]);
                block.asm.i64(16);
                block.asm.op(op::I64_SHL);
            },
            |block| block.with_middle(d, value),
        );
        self.set(AC + d);
    }

    // Address registers.

    fn step_by_code(&mut self, code: u16) {
        let n = usize::from(code & 3);
        match code >> 2 & 7 {
            _ if code >= 0x10 => self.step_by(n, 4 + usize::from(code >> 2 & 3), false),
            1 => self.step(n, false),
            2 => self.step(n, true),
            3 => self.step_by(n, 4 + n, true),
            _ => {}
        }
    }

    /// Puts what `wr` makes of its ring on the stack: the size of the block, less one.
    fn ring_mask(&mut self, n: usize) {
        self.asm.i32(u32::MAX);
        self.get(WR + n);
        self.asm.with(1, op::I32_OR);
        self.asm.op(op::I32_CLZ);
        self.asm.op(op::I32_SHR_U);
    }

    /// One up or down. A ring of all addresses needs no rule of its own.
    fn step(&mut self, n: usize, up: bool) {
        let word = self.spare.word;
        self.ring_mask(n);
        self.asm.set(word);
        // up:   ar + 1 - (place == mask ? wr + 1 : 0)
        // down: ar - 1 + (place - 1 < mask - wr ? wr + 1 : 0)
        self.get(n);
        self.asm.with(if up { 1 } else { u32::MAX }, op::I32_ADD);
        self.get(WR + n);
        self.asm.with(1, op::I32_ADD);
        self.asm.i32(0);
        self.get(n);
        self.asm.get(word);
        self.asm.op(op::I32_AND);
        if up {
            self.asm.get(word);
            self.asm.op(op::I32_EQ);
        } else {
            self.asm.with(1, op::I32_SUB);
            self.asm.get(word);
            self.get(WR + n);
            self.asm.ops(&[op::I32_SUB, op::I32_LT_S]);
        }
        self.asm.op(op::SELECT);
        self.asm.op(if up { op::I32_SUB } else { op::I32_ADD });
        self.asm.with(0xFFFF, op::I32_AND);
        self.set(n);
    }

    /// By an index register, or by its opposite. See `Core::step`.
    fn step_by(&mut self, n: usize, index: usize, back: bool) {
        let (mask, by) = (self.spare.word, self.spare.other);
        self.ring_mask(n);
        self.asm.set(mask);
        if back {
            self.asm.i32(0);
        }
        self.get(index);
        if back {
            self.asm.op(op::I32_SUB);
        }
        self.asm.op(op::I32_EXTEND16);
        self.asm.set(by);
        // ar + by - (goes over the end) + (goes over the beginning)
        self.get(n);
        self.asm.get(by);
        self.asm.op(op::I32_ADD);
        for over in [true, false] {
            self.get(WR + n);
            self.asm.with(1, op::I32_ADD);
            self.asm.i32(0);
            self.get(n);
            self.asm.get(mask);
            self.asm.op(op::I32_AND);
            self.asm.get(by);
            self.asm.op(op::I32_ADD);
            self.asm.get(mask);
            if !over {
                self.get(WR + n);
                self.asm.op(op::I32_SUB);
            }
            self.asm.op(if over { op::I32_GT_S } else { op::I32_LT_S });
            self.asm.get(by);
            self.asm
                .with(0, if over { op::I32_GT_S } else { op::I32_LT_S });
            self.asm.ops(&[op::I32_AND, op::SELECT]);
            self.asm.op(if over { op::I32_SUB } else { op::I32_ADD });
        }
        self.asm.with(0xFFFF, op::I32_AND);
        self.set(n);
    }

    fn go_on(&mut self, n: usize, by_index: bool) {
        if by_index {
            self.step_by(n, 4 + n, false);
        } else {
            self.step(n, true);
        }
    }

    // Memory.

    /// Loads from the address in `at` into a variable for loads.
    fn load(&mut self, at: Local, which: usize) {
        self.asm.get(at);
        self.asm.with(DATA_END, op::I32_LT_U);
        self.asm.if_(Hint::Often, Some(Kind::I32));
        self.asm.get(at);
        self.asm.with(1, op::I32_SHL);
        self.asm.access(Access::I32Load16, self.places.data, true);
        self.asm.else_();
        self.asm.get(at);
        self.asm.with(FILTERS_END, op::I32_LT_U);
        self.asm.if_(Hint::None, Some(Kind::I32));
        self.asm.get(at);
        self.asm.with(DATA_END, op::I32_SUB);
        self.asm.with(1, op::I32_SHL);
        let filters = self.places.filters;
        self.asm.access(Access::I32Load16, filters, true);
        self.asm.else_();
        self.asm.get(CORE);
        self.asm.get(at);
        self.asm.i64(0);
        self.asm.call(self.places.read);
        self.heed();
        self.asm.end();
        self.asm.end();
        self.asm.set(self.spare.loaded[which]);
    }

    /// A call left a word and, above it, whether to stop. The word stays.
    fn heed(&mut self) {
        let word = self.spare.word;
        self.asm.op(op::I32_WRAP);
        self.asm.tee(word);
        self.asm.with(16, op::I32_SHR_U);
        self.asm.get(self.stop);
        self.asm.op(op::I32_OR);
        self.asm.set(self.stop);
        self.asm.get(word);
        self.asm.with(0xFFFF, op::I32_AND);
    }

    /// Stores a variable for loads at the address in `at`.
    fn store(&mut self, at: Local, which: usize) {
        let value = self.spare.loaded[which];
        self.asm.get(at);
        self.asm.with(DATA_END, op::I32_LT_U);
        self.asm.if_(Hint::Often, None);
        self.asm.get(at);
        self.asm.with(1, op::I32_SHL);
        self.asm.get(value);
        self.asm.access(Access::I32Store16, self.places.data, true);
        self.asm.get(self.writes);
        self.asm.with(1, op::I32_ADD);
        self.asm.set(self.writes);
        self.asm.else_();
        self.asm.get(CORE);
        self.asm.get(at);
        self.asm.get(value);
        self.asm.op(op::I64_EXTEND_U);
        self.asm.call(self.places.write);
        self.heed();
        self.asm.op(op::DROP);
        self.asm.end();
    }

    /// Remembers the address in an address register.
    fn address(&mut self, n: usize, which: usize) -> Local {
        let at = self.spare.at[which];
        self.get(n);
        self.asm.set(at);
        at
    }

    /// See `Core::beside`. Gives also whether memory was reached.
    fn beside(&mut self, code: u16) -> (Loaded, bool) {
        let n = usize::from(code & 3);
        let [first, second] = self.spare.loaded;
        match code >> 4 {
            0 => {
                self.step_by_index_code(code, n);
                ([None; 2], false)
            }
            1 => {
                self.source(n);
                self.asm.set(first);
                ([Some(0x18 + usize::from(code >> 2 & 3)), None], false)
            }
            2 | 3 => {
                self.source(usize::from(code >> 3 & 3));
                self.asm.set(first);
                let at = self.address(n, 0);
                self.store(at, 0);
                self.go_on(n, code & 4 != 0);
                ([None; 2], true)
            }
            4..=7 => {
                let at = self.address(n, 0);
                self.load(at, 0);
                self.go_on(n, code & 4 != 0);
                ([Some(0x18 + usize::from(code >> 3 & 7)), None], true)
            }
            8..=11 => {
                let (from, to) = if code & 2 != 0 { (3, 0) } else { (0, 3) };
                self.middle_held(usize::from(code & 1));
                self.asm.set(second);
                let at = self.address(from, 0);
                self.load(at, 0);
                let at = self.address(to, 1);
                self.store(at, 1);
                self.go_on(0, code & 4 != 0);
                self.go_on(3, code & 8 != 0);
                ([Some(0x18 + usize::from(code >> 4 & 3)), None], true)
            }
            _ => {
                let bit = |bit: u16| usize::from(code >> bit & 1);
                let (from, one, other) = if n == 3 {
                    (bit(5), 0x1A + bit(4), 0x18 + bit(4))
                } else {
                    (n, 0x18 + 2 * bit(5), 0x19 + 2 * bit(4))
                };
                let at = self.address(from, 0);
                self.load(at, 0);
                let at = self.address(3, 1);
                self.load(at, 1);
                self.go_on(from, code & 4 != 0);
                self.go_on(3, code & 8 != 0);
                ([Some(one), Some(other)], true)
            }
        }
    }

    /// Steps beside a calculation: the third kind goes up by the index.
    fn step_by_index_code(&mut self, code: u16, n: usize) {
        match code >> 2 {
            1 => self.step(n, false),
            2 => self.step(n, true),
            3 => self.step_by(n, 4 + n, false),
            _ => {}
        }
    }

    fn finish(&mut self, loaded: Loaded) {
        for (register, value) in loaded.into_iter().zip(self.spare.loaded) {
            if let Some(register) = register {
                self.write_register(register, value);
            }
        }
    }

    fn source(&mut self, n: usize) {
        if n < 2 {
            self.read_register(28 + n);
        } else {
            self.middle_held(n & 1);
        }
    }

    // Codes that begin with 0. They give whether the block goes on.

    fn control(&mut self, code: u16) -> bool {
        let register = usize::from(code & 31);
        let (at, value) = (self.spare.at[0], self.spare.loaded[0]);
        match code {
            0 => {}
            0x0004..=0x001F => self.step_by_code(code),
            0x0040..=0x005F => return self.repeat(None, register),
            0x0060..=0x007F => return self.start_loop(None, register),
            0x0080..=0x009F => {
                let constant = self.second_word();
                self.asm.i32(constant.into());
                self.asm.set(value);
                self.write_register(register, value);
            }
            0x00C0..=0x00FF => {
                let place = self.second_word();
                self.asm.i32(place.into());
                self.asm.set(at);
                if code & 0x20 == 0 {
                    self.load(at, 0);
                    self.write_register(register, value);
                } else {
                    self.read_register(register);
                    self.asm.set(value);
                    self.store(at, 0);
                }
                if u32::from(place) >= DATA_END {
                    self.look_at_stop();
                }
            }
            0x0200..=0x03FF => return self.with_constant(code),
            0x0400..=0x07FF => {
                let d = usize::from(code >> 8 & 1);
                self.add_constant(d, i64::from(code as i8) << 16, code & 0x0200 != 0);
            }
            _ => {
                self.asm.i32(u32::from(code as i8 as u16));
                self.asm.set(value);
                self.write_register(0x18 + usize::from(code >> 8 & 7), value);
            }
        }
        true
    }

    fn second_word(&mut self) -> u16 {
        self.cycles += 1;
        self.fetch()
    }

    fn with_constant(&mut self, code: u16) -> bool {
        let d = usize::from(code >> 8 & 1);
        let always = code & 15 == 15;
        match code & 0xFF {
            0x10..=0x1F => {
                let (n, value) = (usize::from(code & 3), self.spare.loaded[0]);
                self.get(n);
                self.asm.with(PROGRAM_WORDS as u32, op::I32_LT_U);
                self.asm.if_(Hint::Often, Some(Kind::I32));
                self.get(n);
                self.asm.with(1, op::I32_SHL);
                let program = self.places.program;
                self.asm.access(Access::I32Load16, program, true);
                self.asm.else_();
                self.asm.i32(0);
                self.asm.end();
                self.asm.set(value);
                self.load_middle(d, value);
                self.step_by_index_code(code & 15, n);
            }
            kind @ (0x00 | 0x20 | 0x40 | 0x60 | 0x80 | 0xA0 | 0xC0) => {
                let constant = self.second_word();
                match kind {
                    0x00 | 0x80 => {
                        let wide = i64::from(constant as i16) << 16;
                        self.add_constant(d, wide, kind == 0x80);
                    }
                    0x20 | 0x40 | 0x60 => {
                        self.middle(d);
                        self.asm.with(
                            constant.into(),
                            match kind {
                                0x20 => op::I32_XOR,
                                0x40 => op::I32_AND,
                                _ => op::I32_OR,
                            },
                        );
                        self.set_middle(d);
                    }
                    _ => {
                        self.get(MODES);
                        self.asm.with(u32::from(!status::LOGIC_ZERO), op::I32_AND);
                        self.middle(d);
                        self.asm.with(constant.into(), op::I32_AND);
                        let wanted = if kind == 0xA0 { 0 } else { constant };
                        self.asm.with(wanted.into(), op::I32_EQ);
                        self.asm
                            .with(status::LOGIC_ZERO.trailing_zeros(), op::I32_SHL);
                        self.asm.op(op::I32_OR);
                        self.set(MODES);
                    }
                }
            }
            0x70..=0x7F => {
                if !always {
                    self.condition(code);
                    self.asm.op(op::I32_EQZ);
                    self.asm.if_(Hint::None, None);
                    self.fall_to(self.after_next());
                    self.asm.end();
                }
            }
            0x90..=0x9F => {
                let from = self.pc;
                let to = self.second_word();
                if !always {
                    self.condition(code);
                    self.asm.if_(Hint::None, None);
                }
                self.exit(Goal::Known(to), if to <= from { TURN } else { 0 });
                if always {
                    return false;
                }
                self.asm.end();
            }
            0xB0..=0xBF => {
                let to = self.second_word();
                if !always {
                    self.condition(code);
                    self.asm.if_(Hint::None, None);
                }
                self.push_place();
                self.exit(Goal::Known(to), 0);
                if always {
                    return false;
                }
                self.asm.end();
            }
            // 0xD0..=0xDF
            _ => {
                if !always {
                    self.condition(code);
                    self.asm.if_(Hint::None, None);
                }
                self.pop(CALLS);
                self.asm.set(PC);
                self.exit(Goal::Counter, 0);
                if always {
                    return false;
                }
                self.asm.end();
            }
        }
        true
    }

    /// Where the program is after the next instruction, if it passes over it.
    fn after_next(&self) -> u16 {
        let next = self.word_at(self.pc);
        self.pc.wrapping_add(1 + u16::from(is_long(next)))
    }

    /// The program will come back to the present place.
    fn push_place(&mut self) {
        let place = u32::from(self.pc);
        self.push(CALLS, |block| block.asm.i32(place));
    }

    /// See `Core::condition`.
    fn condition(&mut self, code: u16) {
        let code = code & 15;
        match code >> 1 {
            0 => self.is_less(),
            1 => {
                self.is_less();
                self.is_zero();
                self.asm.op(op::I32_OR);
            }
            2 => self.is_zero(),
            3 => self.get(CARRY),
            4 => self.is_above_32(),
            5 => {
                self.is_above_32();
                // The two top bits are equal.
                self.get(RESULT);
                self.get(RESULT);
                self.asm.i64(1);
                self.asm.ops(&[op::I64_SHL, op::I64_XOR]);
                self.asm.i64(1 << 31);
                self.asm.ops(&[op::I64_AND, op::I64_EQZ, op::I32_OR]);
                self.is_zero();
                self.asm.ops(&[op::I32_EQZ, op::I32_AND]);
            }
            6 => {
                self.get(MODES);
                self.asm
                    .with(status::LOGIC_ZERO.trailing_zeros(), op::I32_SHR_U);
                self.asm.with(1, op::I32_AND);
            }
            _ => self.get(OVERFLOW),
        }
        // Mostly it is the odd one of two that holds so.
        let odd = !matches!(code, 10 | 11 | 14);
        if (code & 1 != 0) != odd {
            self.asm.op(op::I32_EQZ);
        }
    }

    fn is_zero(&mut self) {
        self.get(RESULT);
        self.asm.op(op::I64_EQZ);
    }

    fn is_less(&mut self) {
        self.get(RESULT);
        self.asm.i64(0);
        self.asm.op(op::I64_LT_S);
        self.get(OVERFLOW);
        self.asm.op(op::I32_NE);
    }

    fn is_above_32(&mut self) {
        self.get(RESULT_WIDE);
        self.get(RESULT_WIDE);
        self.asm.ops(&[op::I32_WRAP, op::I64_EXTEND_S, op::I64_NE]);
    }

    // Codes that begin with 1.

    fn constants_and_moves(&mut self, code: u16) -> bool {
        let register = usize::from(code >> 5 & 7);
        match code >> 8 & 15 {
            0 => return self.repeat(Some(code & 0xFF), 0),
            1 => return self.start_loop(Some(code & 0xFF), 0),
            2 | 3 => return self.change_mode(1 << ((code & 7) + 6), code & 0x0100 != 0),
            6 => {
                let (at, value) = (self.spare.at[0], self.spare.loaded[0]);
                let constant = self.second_word();
                self.asm.i32(u32::from(0xFF00 | code & 0xFF));
                self.asm.set(at);
                self.asm.i32(constant.into());
                self.asm.set(value);
                self.store(at, 0);
                self.look_at_stop();
            }
            7 => {
                let always = code & 15 == 15;
                if !always {
                    self.condition(code);
                    self.asm.if_(Hint::None, None);
                }
                self.get(register);
                self.asm.set(PC);
                if code & 16 != 0 {
                    self.push_place();
                }
                self.exit(Goal::Counter, 0);
                if always {
                    return false;
                }
                self.asm.end();
            }
            _ => self.plain(code),
        }
        true
    }

    fn change_mode(&mut self, bit: u16, on: bool) -> bool {
        self.set_mode(bit, on);
        if on && bit & (status::INTERRUPTS | status::OUTSIDE_INTERRUPTS) != 0 {
            // Something may have waited for this.
            self.look_for_loop_end(self.pc);
            self.end_here(Goal::Known(self.pc));
            return false;
        }
        true
    }

    pub(super) fn set_mode(&mut self, bit: u16, on: bool) {
        self.get(MODES);
        if on {
            self.asm.with(bit.into(), op::I32_OR);
        } else {
            self.asm.with(u32::from(!bit), op::I32_AND);
        }
        self.set(MODES);
        let (known, value) = &mut self.known_modes;
        *known |= bit & LOOKED_AT;
        *value = *value & !bit | if on { bit } else { 0 };
    }

    /// Shifts by constants, moves, and accesses at an address register.
    fn move_or_access(&mut self, code: u16) {
        let register = usize::from(code & 31);
        let value = self.spare.loaded[0];
        match code >> 8 & 15 {
            4 | 5 => {
                let (d, count) = (usize::from(code >> 8 & 1), code & 63);
                let left = code & 0x40 == 0 || count == 0;
                self.shift_by_constant(d, count.into(), left, code & 0x80 != 0);
            }
            8..=11 => {
                let n = usize::from(code >> 5 & 3);
                // The register may be the address register itself, or a stack.
                if code & 0x0200 == 0 {
                    let at = self.address(n, 0);
                    self.load(at, 0);
                    self.write_register(register, value);
                } else {
                    self.read_register(register);
                    self.asm.set(value);
                    let at = self.address(n, 0);
                    self.store(at, 0);
                }
                match code >> 7 & 3 {
                    0 => {}
                    1 => self.step(n, false),
                    2 => self.step(n, true),
                    _ => self.step_by(n, 4 + n, false),
                }
                self.look_at_stop();
            }
            _ => {
                self.read_register(register);
                self.asm.set(value);
                self.write_register(usize::from(code >> 5 & 31), value);
            }
        }
    }

    // Loops.

    /// Does the next instruction many times. The number is a constant or in a register.
    fn repeat(&mut self, count: Option<u16>, register: usize) -> bool {
        let code = self.word_at(self.pc);
        if !is_repeatable(code) {
            self.lend();
            return false;
        }
        self.pc = self.pc.wrapping_add(1);
        let rounds = self.spare.rounds;
        match count {
            Some(count) => {
                self.cycles += u32::from(count);
                self.asm.i32(count.into());
            }
            None => {
                self.read_register(register);
                self.asm.set(rounds);
                self.asm.get(LEFT);
                self.asm.get(rounds);
                self.asm.op(op::I32_SUB);
                self.asm.set(LEFT);
                self.asm.get(rounds);
            }
        }
        self.asm.tee(rounds);
        self.asm.if_(Hint::Often, None);
        self.asm.loop_();
        let depth = self.asm.depth;
        self.round_of_one = true;
        self.plain(code);
        self.round_of_one = false;
        self.asm.get(rounds);
        self.asm.with(1, op::I32_SUB);
        self.asm.tee(rounds);
        self.asm.br_if(depth);
        self.asm.end();
        self.asm.end();
        self.look_at_stop();
        if count.is_none() {
            // The time for the rest of the block may be gone.
            self.fall_to(self.pc);
            return false;
        }
        true
    }

    fn start_loop(&mut self, count: Option<u16>, register: usize) -> bool {
        let rounds = self.spare.rounds;
        let end = self.second_word();
        let last = self.word_at(end);
        let after = end.wrapping_add(1 + u16::from(is_long(last)));
        match count {
            Some(0) => {
                self.fall_to(after);
                return false;
            }
            Some(_) => {}
            None => {
                self.read_register(register);
                self.asm.tee(rounds);
                self.asm.op(op::I32_EQZ);
                self.asm.if_(Hint::Seldom, None);
                self.fall_to(after);
                self.asm.end();
            }
        }
        self.push_place();
        self.push(LOOP_ENDS, |block| block.asm.i32(end.into()));
        self.push(LOOP_COUNTS, |block| match count {
            Some(count) => block.asm.i32(count.into()),
            None => block.asm.get(rounds),
        });
        self.just_started = true;
        true
    }
}
