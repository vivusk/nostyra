//! Runs programs, pair by pair.

use super::elementary::elementary;
use super::lower::divided;
use super::pair::{what, Pair, Word};
use super::upper::{flags_of, status_of};
use super::{status, Vu};

/// Cycles until the result of a calculation can be used, and until its flags show.
pub const LATENCY: u32 = 4;
/// A program that is still not over after so many cycles is stopped. That is looked at
/// after branches, and where the program goes on at the start of its memory.
pub const LONGEST_RUN: u32 = if cfg!(test) { 4 << 12 } else { 488 << 12 };

/// A result that shows later: when, and what.
#[derive(Clone, Copy, Default, Debug)]
struct Later {
    at: u32,
    value: u32,
    more: u32,
    waiting: bool,
}

/// The pipelines while a program runs, in cycles since its start.
struct Pipes {
    now: u32,
    /// Everything up to this cycle has become visible.
    landed: u32,
    vectors: [[u32; 4]; 32],
    integers: [u32; 16],
    /// Flags of calculations and of `clip`, a place per cycle.
    flags: [Later; 8],
    clips: [Later; 8],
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
            landed: 0,
            vectors: [[0; 4]; 32],
            integers: [0; 16],
            flags: [Later::default(); 8],
            clips: [Later::default(); 8],
            clip: self.reg.clip,
            q: Later::default(),
            p: Later::default(),
            before: (0, 0),
        };
        let last = (self.code.len() / 8 - 1) as u32;
        let mut pc = pc & last;
        // Where the pair after the next one is, after a branch.
        let mut goal = None;
        let mut ends = false;
        let mut slot = false;
        loop {
            let pair = self.pair(pc);
            let next = (pc + 1) & last;
            let branch = self.step(&pair, pc, &mut pipes, kick);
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
        // What is under way comes to its end.
        pipes.now += 64;
        self.land(&mut pipes);
        self.reg.pc = pc;
        pipes.now - 64
    }

    /// Makes results visible whose time has come.
    fn land(&mut self, pipes: &mut Pipes) {
        let now = pipes.now;
        // In the order in which they were made. Nothing is under way for longer than that.
        for at in pipes.landed + 1..=now.min(pipes.landed + LATENCY + 1) {
            let i = at as usize & 7;
            for (list, clip) in [(&mut pipes.flags, false), (&mut pipes.clips, true)] {
                let later = &mut list[i];
                if later.waiting && later.at <= now {
                    later.waiting = false;
                    if clip {
                        self.reg.clip = later.value;
                    } else {
                        // Only what the program looks at is kept.
                        let (mac, status) = (self.reg.mac, self.reg.status);
                        self.set_flags(later.value);
                        if !self.looks_at_mac {
                            self.reg.mac = mac;
                        }
                        if !self.looks_at_status {
                            self.reg.status = status;
                        }
                    }
                }
            }
        }
        pipes.landed = now;
        if pipes.q.waiting && pipes.q.at <= now {
            pipes.q.waiting = false;
            self.reg.q = pipes.q.value;
            self.set_division(pipes.q.more);
        }
        if pipes.p.waiting && pipes.p.at <= now {
            pipes.p.waiting = false;
            self.reg.p = pipes.p.value;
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

    /// Lets time pass until everything that a pair needs is there.
    fn wait(&mut self, pair: &Pair, pipes: &mut Pipes) {
        let mut at = pipes.now;
        for (number, fields) in pair.reads {
            for (i, ready) in pipes.vectors[number as usize].iter().enumerate() {
                if fields >> (3 - i) & 1 != 0 {
                    at = at.max(*ready);
                }
            }
        }
        let mut left = pair.integers_read;
        while left != 0 {
            at = at.max(pipes.integers[left.trailing_zeros() as usize]);
            left &= left - 1;
        }
        if pair.is(what::DIVIDES | what::WAITS_Q) && pipes.q.waiting {
            at = at.max(pipes.q.at);
        }
        if pair.is(what::ELEMENTARY | what::WAITS_P) && pipes.p.waiting {
            at = at.max(pipes.p.at);
        }
        pipes.now = at;
        self.land(pipes);
    }

    /// Runs a pair. Gives where it branches to.
    fn step(
        &mut self,
        pair: &Pair,
        pc: u32,
        pipes: &mut Pipes,
        kick: &mut dyn FnMut(&mut Vu, Kick),
    ) -> Option<u32> {
        let sent = pipes.now;
        self.wait(pair, pipes);
        let now = pipes.now;
        if now > sent {
            // Whatever the pair before wrote has arrived meanwhile.
            pipes.before = (0, 0);
        }
        let place = (now + LATENCY) as usize & 7;
        let (upper, lower) = (Word(pair.upper), Word(pair.lower));

        let calculated = self.reg.calculate(upper);
        if pair.is(what::CLIPS) {
            pipes.clip = (pipes.clip << 6 | self.reg.clipped(upper)) & 0xFF_FFFF;
            pipes.clips[place] = Later {
                at: now + LATENCY,
                value: pipes.clip,
                more: 0,
                waiting: true,
            };
        }
        let mut branch = None;
        let before = std::mem::take(&mut pipes.before);
        if pair.is(what::NUMBER) {
            self.reg.i = pair.lower;
        } else if pair.is(what::BRANCH) {
            branch = self.branch(lower, pc, before);
        } else if pair.is(what::LOOKS_AT_MAC | what::LOOKS_AT_STATUS | what::LOOKS_AT_CLIP) {
            let value = self.look_at_flags(lower);
            self.reg.vi[pair.integer_written.trailing_zeros() as usize & 15] = value;
            self.reg.vi[0] = 0;
        } else if pair.is(what::DIVIDES) {
            let s = self.reg.vf[lower.fs()][lower.fsf()];
            let t = self.reg.vf[lower.ft()][lower.ftf()];
            let (value, more) = divided(lower, s, t);
            pipes.q = Later {
                at: now + pair.division_cycles(),
                value,
                more,
                waiting: true,
            };
        } else if pair.is(what::ELEMENTARY) {
            pipes.p = Later {
                at: now + pair.elementary_cycles(),
                value: elementary(lower, &self.reg.vf[lower.fs()]),
                more: 0,
                waiting: true,
            };
        } else {
            match (lower.0 >> 25, lower.number()) {
                (0x11, _) => {
                    pipes.clip = lower.0 & 0xFF_FFFF;
                    pipes.clips = [Later::default(); 8];
                    self.reg.clip = pipes.clip;
                }
                (0x15, _) => {
                    self.reg.status = self.reg.status & 0x3F | lower.flags() & status::STICKY;
                }
                (0x40, 164) => {
                    let value = [self.reg.p; 4];
                    self.write_vector(pair.writes[1], &value);
                }
                (0x40, 172) => {
                    let at = self.reg.vi[lower.is()];
                    kick(self, (at, now));
                }
                _ => {
                    let result = self.lower(lower);
                    if let Some(value) = result.vector {
                        self.write_vector(pair.writes[1], &value);
                    }
                    if let (Some(value), true) = (result.integer, pair.integer_written != 0) {
                        let number = pair.integer_written.trailing_zeros() as usize;
                        if pair.is(what::LOADS_INTEGER) {
                            pipes.integers[number] = now + LATENCY;
                        } else {
                            pipes.before = (pair.integer_written, self.reg.vi[number]);
                        }
                        self.reg.vi[number] = value;
                    }
                }
            }
        }
        if let Some(calculated) = calculated {
            let fields = upper.fields();
            if calculated.accumulator {
                super::upper::put(&mut self.reg.acc, fields, &calculated.value);
            } else {
                self.write_vector(pair.writes[0], &calculated.value);
            }
            if pair.is(what::FLAGS) && (self.looks_at_mac || self.looks_at_status) {
                pipes.flags[place] = Later {
                    at: now + LATENCY,
                    value: flags_of(&calculated.value, fields),
                    more: 0,
                    waiting: true,
                };
            }
        }
        for (number, fields) in pair.writes {
            for (i, ready) in pipes.vectors[number as usize].iter_mut().enumerate() {
                if fields >> (3 - i) & 1 != 0 {
                    *ready = now + LATENCY;
                }
            }
        }
        pipes.now = now + 1;
        branch
    }

    /// Whether and where a branch goes. It writes its link itself.
    fn branch(&mut self, op: Word, pc: u32, (written, old): (u16, u32)) -> Option<u32> {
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

    fn look_at_flags(&self, op: Word) -> u32 {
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
