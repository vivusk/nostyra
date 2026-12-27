//! Loops that count a word in memory up or down until it has some value. The console's
//! own library waits like that, over a thousand turns each time that it asks whether a
//! channel is still at work. What is left of the count tells how many turns are left, and
//! all but the last can be taken at once: every register that a turn writes comes from the
//! word alone.

use super::op::{branches, cycles, Op, LONGEST};
use crate::bus::place;
use crate::console::Console;

/// What a register or the word has during a turn.
#[derive(Clone, Copy, PartialEq)]
enum Value {
    /// What it had before the loop.
    Old,
    /// The word at the start of the turn, and this more.
    Count(u32),
}

pub struct Counting {
    /// The register and the distance that lead to the word.
    base: usize,
    away: u32,
    /// What a turn adds to the word: one, or one less.
    step: u32,
    /// What the branch compares: the word and this more, with a register.
    more: u32,
    limit: usize,
    /// Cycles of a turn.
    turn: u32,
}

/// Follows a turn, instruction by instruction.
struct Turn {
    registers: [Value; 32],
    /// The registers that have to stay as they were.
    kept: u32,
    written: u32,
    word: Value,
    place: Option<(usize, u32)>,
}

impl Turn {
    /// Whether the access is one of the word.
    fn is_word(&mut self, op: Op) -> bool {
        let place = (op.rs(), op.simm());
        self.kept |= 1 << op.rs();
        *self.place.get_or_insert(place) == place
    }

    fn put(&mut self, register: usize, value: Value) -> bool {
        self.written |= 1 << register;
        self.registers[register] = value;
        register != 0
    }

    /// Whether the loop may have this instruction in it.
    fn follow(&mut self, code: u32) -> bool {
        let op = Op(code);
        match op.kind() {
            0 => code == 0,
            // addiu
            9 => match self.registers[op.rs()] {
                Value::Count(more) => self.put(op.rt(), Value::Count(more.wrapping_add(op.simm()))),
                Value::Old => false,
            },
            // lw, sw
            35 => self.is_word(op) && self.put(op.rt(), self.word),
            43 => {
                self.word = self.registers[op.rt()];
                self.is_word(op) && self.word != Value::Old
            }
            _ => false,
        }
    }
}

impl Console {
    /// The loop at `start`, if it is one that only counts.
    pub fn counting(&self, start: u32) -> Option<Counting> {
        let mut turn = Turn {
            registers: [Value::Old; 32],
            kept: 0,
            written: 0,
            word: Value::Count(0),
            place: None,
        };
        let mut spent = 0;
        for i in 0..LONGEST {
            let pc = start.wrapping_add(i * 4);
            let code = self.code_at(pc);
            spent += cycles(code);
            if !branches(code) {
                if !turn.follow(code) {
                    return None;
                }
                continue;
            }
            // bne
            let op = Op(code);
            if op.kind() != 5 || op.near(pc) != start {
                return None;
            }
            let compared = [op.rs(), op.rt()].map(|r| turn.registers[r]);
            let (more, limit) = match compared {
                [Value::Count(more), Value::Old] => (more, op.rt()),
                [Value::Old, Value::Count(more)] => (more, op.rs()),
                _ => return None,
            };
            let slot = self.code_at(pc.wrapping_add(4));
            spent += cycles(slot);
            if branches(slot) || !turn.follow(slot) {
                return None;
            }
            let (Value::Count(step), Some((base, away))) = (turn.word, turn.place) else {
                return None;
            };
            let stays = turn.written & (turn.kept | 1 << limit) == 0;
            return (stays && (step == 1 || step == u32::MAX)).then_some(Counting {
                base,
                away,
                step,
                more,
                limit,
                turn: spent,
            });
        }
        None
    }

    /// Takes all turns at once but the last one before the loop or the slice is over.
    pub fn count_out(&mut self, counting: &Counting) {
        let limit = self.cpu.r(counting.limit);
        let at = (self.cpu.r(counting.base) as u32).wrapping_add(counting.away);
        if place(at).is_none() || self.cpu.slice <= 0 {
            return;
        }
        let word = self.read32(at);
        let left = (limit as u32)
            .wrapping_sub(word.wrapping_add(counting.more))
            .wrapping_mul(counting.step);
        // A word is never the same as a register that holds more than one.
        let left = if limit == limit as i32 as u64 {
            left
        } else {
            u32::MAX
        };
        let turns = left.min((self.cpu.slice as u32 - 1) / counting.turn);
        self.cpu.slice -= (turns * counting.turn) as i32;
        self.write32(at, word.wrapping_add(turns.wrapping_mul(counting.step)));
    }
}
