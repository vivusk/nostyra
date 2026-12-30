//! Runs programs, pair by pair.

use super::elementary::elementary;
use super::lower::{divided, FCSET, FSSET};
use super::pair::{what, Pair, Word};
use super::upper::{flags_of, status_of};
use super::{status, Vu};

/// Cycles until the result of a calculation can be used, and until its flags show.
pub const LATENCY: u32 = 4;
/// A program that is still not over after so many cycles is stopped. That is looked at
/// after branches, and where the program goes on at the start of its memory.
pub const LONGEST_RUN: u32 = if cfg!(test) { 4 << 12 } else { 488 << 12 };

/// A result that shows later: when, and what.
#[derive(Clone, Copy, Debug)]
struct Later {
    at: u32,
    value: u32,
    more: u32,
}

/// What is not under way comes never.
const NEVER: Later = Later {
    at: u32::MAX,
    value: 0,
    more: 0,
};

/// Flags on their way, in the order in which they were made: at most one a cycle, so the
/// fourth before a new one is always there already.
struct Flags {
    list: [(u32, u32); LATENCY as usize],
    /// How many were ever taken out and put in.
    out: u32,
    into: u32,
    /// How many had been taken out when the program looked, and all since then together.
    seen: u32,
    all: u32,
}

impl Flags {
    const NONE: Self = Self {
        list: [(0, 0); LATENCY as usize],
        out: 0,
        into: 0,
        seen: 0,
        all: 0,
    };

    #[inline(always)]
    fn push(&mut self, at: u32, value: u32) {
        if self.into - self.out == LATENCY {
            self.pop();
        }
        self.list[(self.into % LATENCY) as usize] = (at, value);
        self.into += 1;
    }

    #[inline(always)]
    fn pop(&mut self) {
        self.all |= self.list[(self.out % LATENCY) as usize].1;
        self.out += 1;
    }

    /// What there is new at this time: the last one, and all together.
    fn take(&mut self, now: u32) -> Option<(u32, u32)> {
        while self.out != self.into && self.list[(self.out % LATENCY) as usize].0 <= now {
            self.pop();
        }
        if self.seen == self.out {
            return None;
        }
        self.seen = self.out;
        let last = self.list[((self.out - 1) % LATENCY) as usize].1;
        Some((last, std::mem::take(&mut self.all)))
    }
}

/// What the pairs of the last cycles wrote and nobody can use yet, the last one first:
/// fields of vectors, and integers.
#[derive(Default)]
struct Busy {
    fields: [u128; LATENCY as usize - 1],
    integers: [u16; LATENCY as usize - 1],
}

impl Busy {
    /// How many cycles a pair has to wait.
    #[inline(always)]
    fn wait(&self, pair: &Pair) -> u32 {
        let is_read = |i: usize| {
            self.fields[i] & pair.fields_read != 0 || self.integers[i] & pair.integers_read != 0
        };
        let ([a, b, c], [d, e, f]) = (self.fields, self.integers);
        let any = (a | b | c) & pair.fields_read != 0 || (d | e | f) & pair.integers_read != 0;
        match any {
            false => 0,
            _ if is_read(0) => 3,
            _ if is_read(1) => 2,
            _ => 1,
        }
    }

    #[inline(always)]
    fn pass(&mut self, fields: u128, integers: u16) {
        self.fields = [fields, self.fields[0], self.fields[1]];
        self.integers = [integers, self.integers[0], self.integers[1]];
    }
}

/// The pipelines while a program runs, in cycles since its start.
struct Pipes {
    now: u32,
    /// Before this cycle neither `q` nor `p` arrives.
    next: u32,
    busy: Busy,
    /// Flags of calculations and of `clip`.
    flags: Flags,
    clips: Flags,
    /// `clip` as the next one will find it.
    clip: u32,
    q: Later,
    p: Later,
    /// The integer register written by the pair before, with its old value.
    before: (u16, u32),
}

/// What `xgkick` hands over: the place of a packet in data memory, and when.
pub type Kick = (u32, u32);

impl Vu {
    /// Runs from pair `pc` to the end. Gives the cycles it took; `kicks` gets what is to
    /// go to the graphics chip, each at once, through `kick`.
    pub fn run(&mut self, pc: u32, kick: &mut dyn FnMut(&mut Vu, Kick)) -> u32 {
        self.look_at_code();
        let mut pipes = Pipes {
            now: 0,
            next: u32::MAX,
            busy: Busy::default(),
            flags: Flags::NONE,
            clips: Flags::NONE,
            clip: self.reg.clip,
            q: NEVER,
            p: NEVER,
            before: (0, 0),
        };
        // Away while the program runs: it does not change itself.
        let mut pairs = std::mem::take(&mut self.pairs);
        let last = pairs.len() as u32 - 1;
        let mut pc = pc & last;
        // Where the pair after the next one is, after a branch.
        let mut goal = None;
        let mut ends = false;
        let mut slot = false;
        loop {
            let pair = pairs[pc as usize].get_or_insert_with(|| {
                let (upper, lower) = self.words(pc);
                Pair::new(upper, lower)
            });
            let next = (pc + 1) & last;
            let branch = self.step(pair, pc, &mut pipes, kick);
            self.pairs_run += 1;
            let over = ends || (slot || next == 0) && pipes.now > LONGEST_RUN;
            pc = goal.take().unwrap_or(next);
            goal = branch.map(|to| to & last);
            if over {
                break;
            }
            ends = pair.is(what::END);
            slot = pair.is(what::BRANCH);
        }
        self.pairs = pairs;
        // What is under way comes to its end.
        let now = pipes.now;
        pipes.now += 64;
        self.land(&mut pipes);
        self.land_flags(&mut pipes);
        self.reg.pc = pc;
        now
    }

    /// Makes quotients and results of elementary functions visible whose time has come.
    #[inline(never)]
    fn land(&mut self, pipes: &mut Pipes) {
        if pipes.q.at <= pipes.now {
            self.reg.q = pipes.q.value;
            self.set_division(pipes.q.more);
            pipes.q = NEVER;
        }
        if pipes.p.at <= pipes.now {
            self.reg.p = pipes.p.value;
            pipes.p = NEVER;
        }
        pipes.next = pipes.q.at.min(pipes.p.at);
    }

    /// The same for flags. That is soon enough when somebody looks at them.
    fn land_flags(&mut self, pipes: &mut Pipes) {
        if let Some((mac, all)) = pipes.flags.take(pipes.now) {
            // Only what the program looks at is kept.
            if self.looks_at_mac {
                self.reg.mac = mac;
            }
            if self.looks_at_status {
                let status = self.reg.status & !3 | status_of(mac);
                self.reg.status = status | status_of(all) << 6;
            }
        }
        if let Some((clip, _)) = pipes.clips.take(pipes.now) {
            self.reg.clip = clip;
        }
    }

    pub fn set_flags(&mut self, mac: u32) {
        let now = status_of(mac);
        self.reg.mac = mac;
        self.reg.status = self.reg.status & !3 | now | now << 6;
    }

    pub fn set_division(&mut self, bits: u32) {
        let both = status::INVALID | status::DIVIDED;
        self.reg.status = self.reg.status & !both | bits | bits << 6;
    }

    /// Lets time pass until everything that a pair needs is there. Gives whether any did.
    #[inline(always)]
    fn wait(&mut self, pair: &Pair, pipes: &mut Pipes) -> bool {
        let mut cycles = pipes.busy.wait(pair);
        const LONG: u16 = what::DIVIDES | what::WAITS_Q | what::ELEMENTARY | what::WAITS_P;
        if pair.is(LONG) {
            let until = if pair.is(what::DIVIDES | what::WAITS_Q) {
                pipes.q.at
            } else {
                pipes.p.at
            };
            if until != u32::MAX {
                cycles = cycles.max(until.saturating_sub(pipes.now));
            }
        }
        for _ in 0..cycles.min(LATENCY) {
            pipes.busy.pass(0, 0);
        }
        pipes.now += cycles;
        if pipes.next <= pipes.now {
            self.land(pipes);
        }
        cycles > 0
    }

    /// Runs a pair. Gives where it branches to.
    #[inline(always)]
    fn step(
        &mut self,
        pair: &Pair,
        pc: u32,
        pipes: &mut Pipes,
        kick: &mut dyn FnMut(&mut Vu, Kick),
    ) -> Option<u32> {
        if self.wait(pair, pipes) {
            // Whatever the pair before wrote has arrived meanwhile.
            pipes.before = (0, 0);
        }
        let now = pipes.now;
        let lower = Word(pair.lower);

        let calculated = self.reg.calculate(&pair.above);
        if pair.is(what::CLIPS) {
            pipes.clip = (pipes.clip << 6 | self.reg.clipped(Word(pair.upper))) & 0xFF_FFFF;
            pipes.clips.push(now + LATENCY, pipes.clip);
        }
        let mut branch = None;
        let mut loaded = 0;
        if pair.is(what::APART) {
            branch = self.apart(pair, pc, pipes, kick);
        } else {
            pipes.before = (0, 0);
            if pair.is(what::LOADS_INTEGER) {
                loaded = pair.integer_written;
            } else if pair.integer_written != 0 {
                let number = pair.integer_written.trailing_zeros() as usize & 15;
                pipes.before = (pair.integer_written, self.reg.vi[number]);
            }
            self.lower(pair.below, lower);
        }
        if let Some(value) = calculated {
            if pair.above.accumulator {
                let fields = Word(pair.upper).fields();
                super::upper::put(&mut self.reg.acc, fields, &value);
            } else {
                self.write_vector(pair.writes[0], &value);
            }
            if pair.is(what::FLAGS) && (self.looks_at_mac || self.looks_at_status) {
                let fields = Word(pair.upper).fields();
                pipes.flags.push(now + LATENCY, flags_of(&value, fields));
            }
        }
        pipes.busy.pass(pair.fields_written, loaded);
        pipes.now = now + 1;
        branch
    }

    /// Runs a lower instruction that `Vu::lower` does not know.
    fn apart(
        &mut self,
        pair: &Pair,
        pc: u32,
        pipes: &mut Pipes,
        kick: &mut dyn FnMut(&mut Vu, Kick),
    ) -> Option<u32> {
        let (now, op) = (pipes.now, Word(pair.lower));
        let before = std::mem::take(&mut pipes.before);
        if pair.is(what::NUMBER) {
            self.reg.i = pair.lower;
        } else if pair.is(what::BRANCH) {
            return self.branch(op, pc, before);
        } else if pair.is(what::LOOKS_AT_MAC | what::LOOKS_AT_STATUS | what::LOOKS_AT_CLIP) {
            self.land_flags(pipes);
            let value = self.look_at_flags(op);
            self.reg.vi[pair.integer_written.trailing_zeros() as usize & 15] = value;
            self.reg.vi[0] = 0;
        } else if pair.is(what::DIVIDES) {
            let s = self.reg.vf[op.fs()][op.fsf()];
            let t = self.reg.vf[op.ft()][op.ftf()];
            let (value, more) = divided(op, s, t);
            let at = now + pair.division_cycles();
            pipes.q = Later { at, value, more };
            pipes.next = pipes.next.min(at);
        } else if pair.is(what::ELEMENTARY) {
            let at = now + pair.elementary_cycles();
            let value = elementary(op, &self.reg.vf[op.fs()]);
            pipes.p = Later { at, value, more: 0 };
            pipes.next = pipes.next.min(at);
        } else {
            self.land_flags(pipes);
            match pair.below {
                FCSET => {
                    pipes.clip = op.0 & 0xFF_FFFF;
                    pipes.clips = Flags::NONE;
                    self.reg.clip = pipes.clip;
                }
                FSSET => {
                    self.reg.status = self.reg.status & 0x3F | op.flags() & status::STICKY;
                }
                164 => {
                    let value = [self.reg.p; 4];
                    self.write_vector(pair.writes[1], &value);
                }
                _ => {
                    let at = self.reg.vi[op.is()];
                    kick(self, (at, now));
                }
            }
        }
        None
    }

    /// Whether and where a branch goes. It writes its link itself.
    pub(super) fn branch(&mut self, op: Word, pc: u32, (written, old): (u16, u32)) -> Option<u32> {
        let value = |number: usize| {
            let bits = if written >> number & 1 != 0 {
                old
            } else {
                self.reg.vi[number]
            };
            bits as i16
        };
        let (s, t) = (value(op.is()), value(op.it()));
        let kind = op.0 >> 25;
        let taken = match kind {
            0x28 => s == t,
            0x29 => s != t,
            0x2C => s < 0,
            0x2D => s > 0,
            0x2E => s <= 0,
            0x2F => s >= 0,
            _ => true,
        };
        let goal = if matches!(kind, 0x24 | 0x25) {
            self.reg.vi[op.is()]
        } else {
            pc.wrapping_add(1).wrapping_add(op.near())
        };
        if matches!(kind, 0x21 | 0x25) && op.it() != 0 {
            self.reg.vi[op.it()] = pc + 2;
        }
        taken.then_some(goal)
    }

    pub(super) fn look_at_flags(&self, op: Word) -> u32 {
        let reg = &self.reg;
        let (clip, wanted) = (reg.clip, op.0 & 0xFF_FFFF);
        let mask = reg.vi[op.is()];
        match op.0 >> 25 {
            0x10 => u32::from(clip == wanted),
            0x12 => u32::from(clip & wanted != 0),
            0x13 => u32::from(clip | wanted == 0xFF_FFFF),
            0x1C => clip & 0xFFF,
            0x14 => u32::from(reg.status & 0xFFF == op.flags()),
            0x16 => reg.status & op.flags(),
            0x17 => reg.status & 0xFFF | op.flags(),
            0x18 => u32::from(reg.mac == mask),
            0x1A => reg.mac & mask,
            _ => reg.mac | mask,
        }
    }
}
