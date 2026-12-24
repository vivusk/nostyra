//! Skips loops that only wait.
//!
//! Programs wait for the picture in loops that look at a variable again and again, and most
//! of them count down at the same time, to give up some day. Such a loop does the same in
//! every round, except that some values go up or down by the same step each time.
//!
//! This is proved, not guessed. A round is tried out without touching the console: once to
//! see by how much every register and every word it stores to changes, and once more with
//! those steps. If each value again ends up one step further, and no comparison comes out
//! differently for a number of rounds, then these rounds all run through the same
//! instructions. Two real rounds follow, so that the instruction cache has settled and the
//! time of a round is known. Then as many rounds as fit before the next event are taken at
//! once.
//!
//! Nothing here is part of a state, and nothing depends on it: only the time that the host
//! needs.

use crate::code::code_index;
use crate::console::Console;
use crate::memory::{RAM, SCRATCHPAD};
use crate::op::{touches, Kind};

/// The longest round to look at, in instructions.
const LONGEST: u32 = 160;
/// How many words a round may store to.
const WORDS: usize = 6;
/// Less time than this is not worth the effort.
const SHORTEST_WAIT: u64 = 600;
/// Other loops within a round, before it is given up.
const PATIENCE: u32 = 12;

/// Marks addresses in the scratchpad.
const IN_SCRATCHPAD: u32 = 1 << 31;
const NOWHERE: u32 = u32::MAX;

/// A value that is `step` higher in every round.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Moving {
    value: u32,
    step: u32,
}

impl Moving {
    fn fixed(value: u32) -> Self {
        Self { value, step: 0 }
    }

    /// The value, if it is the same in all rounds.
    fn known(self) -> Option<u32> {
        (self.step == 0).then_some(self.value)
    }

    fn after(self, rounds: u64) -> u32 {
        self.value
            .wrapping_add(self.step.wrapping_mul(rounds as u32))
    }

    fn plus(self, other: Self) -> Self {
        Self {
            value: self.value.wrapping_add(other.value),
            step: self.step.wrapping_add(other.step),
        }
    }

    fn minus(self, other: Self) -> Self {
        Self {
            value: self.value.wrapping_sub(other.value),
            step: self.step.wrapping_sub(other.step),
        }
    }
}

/// What a round changes, and what is known about the rounds to come.
#[derive(Clone)]
struct Round {
    r: [Moving; 64],
    words: [(u32, Moving); WORDS],
    word_count: usize,
    /// For so many rounds all comparisons come out the same.
    limit: u64,
}

pub struct Waiting {
    /// Where the rounds start that `round` is about; `NOWHERE` after an event.
    head: u32,
    round: Box<Round>,
    /// Real rounds since then.
    seen: u32,
    clock: u64,
    patience: u32,
    /// For loops that do something: how often to pass by before the next look, and how
    /// often after that.
    rest: Box<[(u16, u16); 256]>,
    /// Every round runs, for comparison.
    pub is_off: bool,
    /// How often the program jumped back.
    #[cfg(test)]
    pub rounds: u64,
}

impl Waiting {
    pub fn new() -> Self {
        Self {
            head: NOWHERE,
            round: Box::new(Round {
                r: [Moving::default(); 64],
                words: [(0, Moving::default()); WORDS],
                word_count: 0,
                limit: 0,
            }),
            seen: 0,
            clock: 0,
            patience: 0,
            rest: Box::new([(0, 0); 256]),
            is_off: false,
            #[cfg(test)]
            rounds: 0,
        }
    }

    pub fn forget(&mut self) {
        self.head = NOWHERE;
    }
}

impl Round {
    /// Notes that a comparison only stays as it is while the value is within a range.
    fn stay_within(&mut self, value: i64, step: u32, from: i64, to: i64) {
        let step = i64::from(step as i32);
        let room = match step {
            0 => return,
            1.. => to - value,
            _ => value - from,
        };
        // The first round is number 0.
        self.limit = self.limit.min((room / step.abs()) as u64 + 1);
    }

    fn is_equal(&mut self, a: Moving, b: Moving) -> bool {
        let difference = a.minus(b);
        let is_equal = difference.value == 0;
        if is_equal {
            self.stay_within(0, difference.step, 0, 0);
        } else {
            let value = i64::from(difference.value);
            self.stay_within(value, difference.step, 1, u32::MAX.into());
        }
        is_equal
    }

    /// Whether `a < b`, where numbers go up to `highest`. `None` if both change.
    fn is_less(
        &mut self,
        a: i64,
        a_step: u32,
        b: i64,
        b_step: u32,
        range: [i64; 2],
    ) -> Option<bool> {
        let is_less = a < b;
        let [lowest, highest] = range;
        match (a_step, b_step) {
            (_, 0) if is_less => self.stay_within(a, a_step, lowest, b - 1),
            (_, 0) => self.stay_within(a, a_step, b, highest),
            (0, _) if is_less => self.stay_within(b, b_step, a + 1, highest),
            (0, _) => self.stay_within(b, b_step, lowest, a),
            _ => return None,
        }
        Some(is_less)
    }

    fn is_less_signed(&mut self, a: Moving, b: Moving) -> Option<bool> {
        let (x, y) = (a.value as i32, b.value as i32);
        let range = [i32::MIN.into(), i32::MAX.into()];
        self.is_less(x.into(), a.step, y.into(), b.step, range)
    }

    fn is_less_unsigned(&mut self, a: Moving, b: Moving) -> Option<bool> {
        let range = [0, u32::MAX.into()];
        self.is_less(a.value.into(), a.step, b.value.into(), b.step, range)
    }

    fn word(&self, place: u32) -> Option<Moving> {
        let words = &self.words[..self.word_count];
        words.iter().find(|word| word.0 == place).map(|word| word.1)
    }

    fn set_word(&mut self, place: u32, value: Moving) -> Option<()> {
        let words = &mut self.words[..self.word_count];
        if let Some(word) = words.iter_mut().find(|word| word.0 == place) {
            word.1 = value;
        } else {
            *self.words.get_mut(self.word_count)? = (place, value);
            self.word_count += 1;
        }
        Some(())
    }
}

/// The word in memory that an address belongs to.
fn place(address: u32) -> Option<u32> {
    let physical = address & 0x1FFF_FFFF;
    if address & 0x5F80_0000 == 0 && address >> 29 != 1 {
        Some(physical & (RAM as u32 - 4))
    } else if matches!(address >> 29, 0 | 4) && physical & 0xFFFF_FC00 == 0x1F80_0000 {
        Some(IN_SCRATCHPAD | physical & (SCRATCHPAD as u32 - 4))
    } else {
        None
    }
}

impl Console {
    /// The program jumped back to where it is now. That may be the start of a round.
    #[inline(always)]
    pub(crate) fn notice_round(&mut self) {
        #[cfg(test)]
        {
            self.waiting.rounds += 1;
        }
        if self.waiting.head == self.cpu.pc {
            self.pass_head();
        } else {
            let rest = &mut self.waiting.rest[self.cpu.pc as usize >> 2 & 0xFF].0;
            if *rest > 0 {
                *rest -= 1;
            } else {
                self.look_at_round();
            }
        }
    }

    #[inline(never)]
    fn look_at_round(&mut self) {
        let is_soon = self.next_event < self.clock.saturating_add(SHORTEST_WAIT);
        if self.waiting.is_off || self.is_plain || is_soon {
            return;
        }
        if self.waiting.head != NOWHERE && self.waiting.patience > 0 {
            self.waiting.patience -= 1;
            return;
        }
        let head = self.cpu.pc;
        let found = self.prove_rounds(head);
        let rest = &mut self.waiting.rest[head as usize >> 2 & 0xFF];
        match found {
            Some(round) if round.limit > 3 => {
                *rest = (0, 0);
                *self.waiting.round = round;
                self.waiting.head = head;
                self.waiting.seen = 0;
                self.waiting.patience = PATIENCE;
            }
            _ => {
                let next = (rest.1 * 2 + 1).min(0xFFF);
                *rest = (next, next);
            }
        }
    }

    /// One more real round is over.
    #[inline(never)]
    fn pass_head(&mut self) {
        let waiting = &mut self.waiting;
        if self.cpu.pending.register != 0 {
            // A load in the slot of the jump: its value belongs to this round, and would
            // arrive after the rounds that are skipped.
            waiting.forget();
            return;
        }
        waiting.seen += 1;
        waiting.patience = PATIENCE;
        if waiting.seen < 2 {
            waiting.clock = self.clock;
            return;
        }
        waiting.head = NOWHERE;
        let period = self.clock - waiting.clock;
        // The end of every round has to come before the event.
        let room = self.next_event.saturating_sub(self.clock + 1);
        let rounds = (room / period.max(1)).min(waiting.round.limit - 2);
        self.clock += rounds * period;
        for (register, moving) in self.cpu.r[..32].iter_mut().zip(&waiting.round.r) {
            *register = Moving {
                value: *register,
                step: moving.step,
            }
            .after(rounds);
        }
        for i in 0..self.waiting.round.word_count {
            let (place, Moving { step, .. }) = self.waiting.round.words[i];
            if step != 0 {
                let value = self.word_at(place);
                self.set_word_at(place, Moving { value, step }.after(rounds));
            }
        }
    }

    fn word_at(&self, place: u32) -> u32 {
        if place & IN_SCRATCHPAD == 0 {
            return self.memory.word(place);
        }
        let at = (place & !IN_SCRATCHPAD) as usize;
        let bytes = self.memory.scratchpad[at..].first_chunk();
        bytes.map_or(0, |&bytes| u32::from_le_bytes(bytes))
    }

    fn set_word_at(&mut self, place: u32, value: u32) {
        let at = (place & !IN_SCRATCHPAD) as usize;
        let memory = if place & IN_SCRATCHPAD == 0 {
            self.code.written(at);
            &mut self.memory.ram[..]
        } else {
            &mut self.memory.scratchpad[..]
        };
        if let Some(target) = memory[at..].first_chunk_mut() {
            *target = value.to_le_bytes();
        }
    }

    /// Finds out what rounds from here on do, if that is always the same.
    fn prove_rounds(&mut self, head: u32) -> Option<Round> {
        if self.cpu.pending.register != 0 || self.cpu.in_slot || self.memory.isolate != 0 {
            return None;
        }
        let mut start = Round {
            r: self.cpu.r.map(Moving::fixed),
            words: [(0, Moving::default()); WORDS],
            word_count: 0,
            limit: u64::MAX,
        };
        let mut end = start.clone();
        self.try_round(&mut end, head)?;
        for (from, to) in start.r[..32].iter_mut().zip(&end.r) {
            from.step = to.value.wrapping_sub(from.value);
        }
        for &(place, to) in &end.words[..end.word_count] {
            let value = self.word_at(place);
            let step = to.value.wrapping_sub(value);
            start.set_word(place, Moving { value, step })?;
        }
        let mut again = start.clone();
        self.try_round(&mut again, head)?;
        let goes_on = |from: Moving, to: Moving| to == from.plus(Moving::fixed(from.step));
        let registers = start.r[..32].iter().zip(&again.r);
        let words = start.words.iter().zip(&again.words);
        let is_proved = again.word_count == start.word_count
            && registers.into_iter().all(|(&from, &to)| goes_on(from, to))
            && words.into_iter().all(|(from, to)| goes_on(from.1, to.1));
        start.limit = again.limit;
        is_proved.then_some(start)
    }

    /// Runs one round on `round` alone. `None` if it does anything that this cannot follow.
    fn try_round(&mut self, round: &mut Round, head: u32) -> Option<()> {
        let mut pc = head;
        let mut left = LONGEST;
        loop {
            let start = pc;
            pc = self.try_block(round, start, &mut left)?;
            // The same condition as for the real rounds.
            if pc == head && pc <= start {
                return Some(());
            }
        }
    }

    fn try_block(&mut self, round: &mut Round, start: u32, left: &mut u32) -> Option<u32> {
        let at = code_index(start)?;
        let mut length = self.code.run(at);
        if length == 0 {
            length = self.decode_block(start, at);
        }
        *left = left.checked_sub(length)?;
        let mut next = start.wrapping_add(length * 4);
        for i in 0..length {
            let op = self.code.op(at + i as usize);
            let a = round.r[usize::from(op.a & 63)];
            let b = round.r[usize::from(op.b & 63)];
            let imm = Moving::fixed(op.imm);
            let here = start.wrapping_add(i * 4);
            // Works out something that only makes sense for values that stay the same.
            let known = |f: fn(u32, u32) -> u32, a: Moving, b: Moving| {
                Some(Moving::fixed(f(a.known()?, b.known()?)))
            };
            let zero = Moving::default();
            let result = match op.kind {
                Kind::Nop => continue,
                Kind::Set => imm,
                Kind::AddImm => a.plus(imm),
                Kind::Add => a.plus(b),
                Kind::Sub => a.minus(b),
                Kind::SltImm => Moving::fixed(round.is_less_signed(a, imm)?.into()),
                Kind::SltuImm => Moving::fixed(round.is_less_unsigned(a, imm)?.into()),
                Kind::Slt => Moving::fixed(round.is_less_signed(a, b)?.into()),
                Kind::Sltu => Moving::fixed(round.is_less_unsigned(a, b)?.into()),
                // Often just a way to copy a register.
                Kind::Or if b == zero => a,
                Kind::Or if a == zero => b,
                Kind::AndImm => known(|a, b| a & b, a, imm)?,
                Kind::OrImm => known(|a, b| a | b, a, imm)?,
                Kind::XorImm => known(|a, b| a ^ b, a, imm)?,
                Kind::And => known(|a, b| a & b, a, b)?,
                Kind::Or => known(|a, b| a | b, a, b)?,
                Kind::Xor => known(|a, b| a ^ b, a, b)?,
                Kind::Nor => known(|a, b| !(a | b), a, b)?,
                Kind::ShiftLeft => known(|a, b| a << (b & 31), b, imm)?,
                Kind::ShiftRight => known(|a, b| a >> (b & 31), b, imm)?,
                Kind::ShiftRightSigned => known(|a, b| (a as i32 >> (b & 31)) as u32, b, imm)?,
                Kind::ShiftLeftBy => known(|a, b| b << (a & 31), a, b)?,
                Kind::ShiftRightBy => known(|a, b| b >> (a & 31), a, b)?,
                Kind::ShiftRightSignedBy => known(|a, b| (b as i32 >> (a & 31)) as u32, a, b)?,
                Kind::LoadWord => self.try_load(round, a, op.imm, 4)?,
                Kind::LoadHalfUnsigned => self.try_load(round, a, op.imm, 2)?,
                Kind::LoadByteUnsigned => self.try_load(round, a, op.imm, 1)?,
                Kind::LoadHalf => {
                    let half = self.try_load(round, a, op.imm, 2)?;
                    known(|a, _| a as i16 as u32, half, zero)?
                }
                Kind::LoadByte => {
                    let byte = self.try_load(round, a, op.imm, 1)?;
                    known(|a, _| a as i8 as u32, byte, zero)?
                }
                Kind::StoreWord => {
                    self.try_store(round, a, op.imm, b, 4)?;
                    continue;
                }
                Kind::StoreHalf => {
                    self.try_store(round, a, op.imm, b, 2)?;
                    continue;
                }
                Kind::StoreByte => {
                    self.try_store(round, a, op.imm, b, 1)?;
                    continue;
                }
                Kind::Jump | Kind::JumpLink => {
                    next = here.wrapping_add(4) & 0xF000_0000 | op.imm;
                    if op.kind == Kind::Jump {
                        continue;
                    }
                    Moving::fixed(here.wrapping_add(8))
                }
                Kind::JumpRegister | Kind::JumpRegisterLink => {
                    next = a.known()?;
                    if op.kind == Kind::JumpRegister {
                        continue;
                    }
                    Moving::fixed(here.wrapping_add(8))
                }
                Kind::BranchEqual
                | Kind::BranchNotEqual
                | Kind::BranchNegative
                | Kind::BranchNotNegative
                | Kind::BranchPositive
                | Kind::BranchNotPositive => {
                    let is_taken = match op.kind {
                        Kind::BranchEqual => round.is_equal(a, b),
                        Kind::BranchNotEqual => !round.is_equal(a, b),
                        Kind::BranchNegative => round.is_less_signed(a, zero)?,
                        Kind::BranchNotNegative => !round.is_less_signed(a, zero)?,
                        Kind::BranchPositive => round.is_less_signed(zero, a)?,
                        _ => !round.is_less_signed(zero, a)?,
                    };
                    if is_taken {
                        next = here.wrapping_add(op.imm);
                    }
                    continue;
                }
                Kind::SlotLoad => {
                    // Arrives behind the next instruction, which must not notice.
                    if i == 0 || code_index(next).is_none() || touches(self.opcode_at(next), op.c) {
                        return None;
                    }
                    match op.b {
                        0x23 => self.try_load(round, a, op.imm, 4)?,
                        0x24 => self.try_load(round, a, op.imm, 1)?,
                        0x25 => self.try_load(round, a, op.imm, 2)?,
                        _ => return None,
                    }
                }
                _ => return None,
            };
            round.r[usize::from(op.c & 63)] = result;
        }
        Some(next)
    }

    fn try_load(&self, round: &Round, base: Moving, offset: u32, bytes: u32) -> Option<Moving> {
        let address = base.known()?.wrapping_add(offset);
        if address & (bytes - 1) != 0 {
            return None;
        }
        let word = match place(address) {
            Some(place) => {
                let stored = round.word(place);
                stored.unwrap_or_else(|| Moving::fixed(self.word_at(place)))
            }
            None => Moving::fixed(self.quiet_register(address)?),
        };
        if bytes == 4 {
            return Some(word);
        }
        let mask = (1 << (8 * bytes)) - 1;
        Some(Moving::fixed(word.known()? >> (8 * (address & 3)) & mask))
    }

    /// Registers that only change with an event, and that nothing happens to when read.
    fn quiet_register(&self, address: u32) -> Option<u32> {
        if !matches!(address >> 29, 0 | 4 | 5) {
            return None;
        }
        match address & 0x1FFF_FFFC {
            0x1F80_1070 => Some(self.interrupts.status),
            0x1F80_1074 => Some(self.interrupts.mask),
            register @ 0x1F80_1080..=0x1F80_10FF => Some(self.read_dma(register)),
            _ => None,
        }
    }

    fn try_store(
        &self,
        round: &mut Round,
        base: Moving,
        offset: u32,
        value: Moving,
        bytes: u32,
    ) -> Option<()> {
        let address = base.known()?.wrapping_add(offset);
        let place = place(address)?;
        let is_code = place & IN_SCRATCHPAD == 0 && self.code.has_code(place as usize);
        if address & (bytes - 1) != 0 || is_code {
            return None;
        }
        if bytes == 4 {
            return round.set_word(place, value);
        }
        let old = self.try_load(round, Moving::fixed(address & !3), 0, 4)?;
        let shift = 8 * (address & 3);
        let mask = ((1 << (8 * bytes)) - 1) << shift;
        let new = old.known()? & !mask | value.known()? << shift & mask;
        round.set_word(place, Moving::fixed(new))
    }
}
