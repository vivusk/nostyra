//! What a stretch of a vector unit's program does and when, worked out before it runs, for
//! `vu::planned` and for translated code: when each pair starts, which results show at that moment, which flags
//! anybody ever sees. `vu::run` finds the same out while it runs.

use crate::vu::pair::{what, Pair};
use crate::vu::run::LATENCY;
use crate::vu::Vu;

/// The most pairs in a block.
pub const LONGEST: usize = 64;

/// The state of the pipelines where a block begins, as cycles from then on. Together
/// with the address it says which translation is the right one.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct Key {
    /// Two bits for each field of each register: cycles until it can be used.
    vectors: [u64; 4],
    integers: u32,
    /// Cycles until a quotient and an elementary function's result show; 0: none waits.
    pub q: u8,
    pub p: u8,
    /// Which flags are on their way, bit n for those that show in n cycles.
    pub macs: u8,
    pub clips: u8,
    /// The integer register that the pair before wrote, if the next one may want to know.
    pub before: u16,
    /// The first pair is the delay slot of a branch whose goal waits in the unit's state.
    pub slot: bool,
    /// The first pair is the last one.
    pub ends: bool,
}

/// Where flags on their way come from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    /// From before the block, to show after so many cycles of it.
    Old(u32),
    /// Calculated by this pair of the block.
    Step(usize),
}

/// What becomes visible at some moment.
#[derive(Clone, Default, Debug)]
pub struct Landing {
    pub q: bool,
    pub p: bool,
    /// In their order; only those that somebody sees.
    pub macs: Vec<Source>,
    pub clip: Option<Source>,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub pair: Pair,
    pub pc: u32,
    /// Before the pair starts.
    pub lands: Landing,
    /// The flags that the pair calculates are seen by somebody.
    pub keeps_mac: bool,
    pub keeps_clip: bool,
    /// The next pair is a branch that wants the old value of the integer register.
    pub keeps_before: bool,
    /// A branch whose delay slot belongs to the next block.
    pub leaves_goal: bool,
    /// Integer registers of which a branch sees the value before the last pair.
    pub sees_before: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    /// Goes on with the next pair.
    Next,
    /// The branch in this step decides; the last pair is its delay slot.
    Branch(usize),
    /// The goal waits in the unit's state: a branch before the block.
    Waiting,
}

pub struct Plan {
    pub steps: Vec<Step>,
    pub end: End,
    /// A branch in the last pair; its goal has to wait in the unit's state.
    pub leaves_branch: bool,
    /// The program is over.
    pub over: bool,
    /// It may have run for too long: somebody has to look.
    pub looks_at_time: bool,
    pub cycles: u32,
    /// What lands with the last pair's end.
    pub last: Landing,
    /// Flags still under way, and in how many cycles they show.
    pub macs: Vec<(Source, u32)>,
    pub clips: Vec<(Source, u32)>,
    pub q_waits: bool,
    pub p_waits: bool,
    after: Pipes,
    /// The register that the last pair wrote.
    written: u16,
}

#[derive(Clone)]
struct Pipes {
    now: u32,
    vectors: [[u32; 4]; 32],
    integers: [u32; 16],
    q: Option<u32>,
    p: Option<u32>,
    macs: Vec<(Source, u32)>,
    clips: Vec<(Source, u32)>,
}

impl Pipes {
    fn new(key: &Key) -> Self {
        let old = |bits: u8| {
            (1..8)
                .filter(|n| bits >> n & 1 != 0)
                .map(|n| (Source::Old(n), n))
                .collect()
        };
        Self {
            now: 0,
            vectors: std::array::from_fn(|r| {
                std::array::from_fn(|i| (key.vectors[r / 8] >> (r % 8 * 8 + i * 2)) as u32 & 3)
            }),
            integers: std::array::from_fn(|r| key.integers >> (r * 2) & 3),
            q: (key.q != 0).then_some(key.q.into()),
            p: (key.p != 0).then_some(key.p.into()),
            macs: old(key.macs),
            clips: old(key.clips),
        }
    }

    /// See `Vu::wait`.
    fn wait(&mut self, pair: &Pair) {
        let mut at = self.now;
        for (number, fields) in pair.reads {
            for (i, ready) in self.vectors[number as usize].iter().enumerate() {
                if fields >> (3 - i) & 1 != 0 {
                    at = at.max(*ready);
                }
            }
        }
        for (number, ready) in self.integers.iter().enumerate() {
            if pair.integers_read >> number & 1 != 0 {
                at = at.max(*ready);
            }
        }
        if pair.is(what::DIVIDES | what::WAITS_Q) {
            at = at.max(self.q.unwrap_or(0));
        }
        if pair.is(what::ELEMENTARY | what::WAITS_P) {
            at = at.max(self.p.unwrap_or(0));
        }
        self.now = at;
    }

    fn land(&mut self) -> Landing {
        let now = self.now;
        let mut landing = Landing {
            q: self.q.take_if(|at| *at <= now).is_some(),
            p: self.p.take_if(|at| *at <= now).is_some(),
            ..Landing::default()
        };
        let landed = |list: &mut Vec<(Source, u32)>| {
            let sources: Vec<Source> = list
                .iter()
                .filter(|(_, at)| *at <= now)
                .map(|(source, _)| *source)
                .collect();
            list.retain(|(_, at)| *at > now);
            sources
        };
        landing.macs = landed(&mut self.macs);
        landing.clip = landed(&mut self.clips).last().copied();
        landing
    }
}

impl Key {
    fn new(pipes: &Pipes) -> Self {
        let left = |at: u32| at.saturating_sub(pipes.now);
        let mut key = Self::default();
        for (r, fields) in pipes.vectors.iter().enumerate() {
            for (i, at) in fields.iter().enumerate() {
                key.vectors[r / 8] |= u64::from(left(*at)) << (r % 8 * 8 + i * 2);
            }
        }
        for (r, at) in pipes.integers.iter().enumerate() {
            key.integers |= left(*at) << (r * 2);
        }
        key.q = left(pipes.q.unwrap_or(0)) as u8;
        key.p = left(pipes.p.unwrap_or(0)) as u8;
        for (_, at) in &pipes.macs {
            key.macs |= 1 << left(*at);
        }
        for (_, at) in &pipes.clips {
            key.clips |= 1 << left(*at);
        }
        key
    }
}

impl Plan {
    pub fn new(vu: &mut Vu, start: u32, key: &Key) -> Self {
        let last_pc = (vu.code.len() / 8 - 1) as u32;
        let mut pipes = Pipes::new(key);
        let mut steps: Vec<Step> = Vec::new();
        let mut pc = start & last_pc;
        let mut end = End::Next;
        let mut before = key.before;
        // Whether the pair is a delay slot, and whether it is the last one.
        let (mut slot, mut over) = (key.slot, key.ends);
        let mut wraps = false;
        loop {
            let pair = vu.pair(pc);
            let sent = pipes.now;
            pipes.wait(&pair);
            if pipes.now > sent {
                // Whatever the pair before wrote has arrived meanwhile.
                before = 0;
            }
            let lands = pipes.land();
            let i = steps.len();
            let now = pipes.now;
            if pair.is(what::CLIPS) {
                pipes.clips.push((Source::Step(i), now + LATENCY));
            }
            if pair.is(what::DIVIDES) {
                pipes.q = Some(now + pair.division_cycles());
            }
            if pair.is(what::ELEMENTARY) {
                pipes.p = Some(now + pair.elementary_cycles());
            }
            if sets_clip(&pair) {
                pipes.clips.clear();
            }
            if pair.is(what::FLAGS) && (vu.looks_at_mac || vu.looks_at_status) {
                pipes.macs.push((Source::Step(i), now + LATENCY));
            }
            if pair.is(what::LOADS_INTEGER) && pair.integer_written != 0 {
                pipes.integers[pair.integer_written.trailing_zeros() as usize] = now + LATENCY;
            }
            for (number, fields) in pair.writes {
                for (i, ready) in pipes.vectors[number as usize].iter_mut().enumerate() {
                    if fields >> (3 - i) & 1 != 0 {
                        *ready = now + LATENCY;
                    }
                }
            }
            pipes.now = now + 1;
            let sees_before = if pair.is(what::BRANCH) {
                before & pair.integers_read
            } else {
                0
            };
            if let (true, Some(step)) = (sees_before != 0, steps.last_mut()) {
                step.keeps_before = true;
            }
            before = written(&pair);
            steps.push(Step {
                pair,
                pc,
                lands,
                keeps_mac: false,
                keeps_clip: false,
                keeps_before: false,
                leaves_goal: false,
                sees_before,
            });
            wraps |= pc == last_pc;
            pc = (pc + 1) & last_pc;
            if slot {
                end = if i == 0 {
                    End::Waiting
                } else {
                    End::Branch(i - 1)
                };
            }
            if slot || over || wraps || steps.len() == LONGEST {
                break;
            }
            (slot, over) = (pair.is(what::BRANCH), pair.is(what::END));
        }
        let last = pipes.land();
        let mut plan = Self {
            end,
            leaves_branch: steps.last().is_some_and(|s| s.pair.is(what::BRANCH)),
            over,
            looks_at_time: !over && (slot || wraps),
            cycles: pipes.now,
            last,
            macs: pipes.macs.clone(),
            clips: pipes.clips.clone(),
            q_waits: pipes.q.is_some(),
            p_waits: pipes.p.is_some(),
            after: pipes,
            written: before,
            steps,
        };
        if let Some(step) = plan.steps.last_mut() {
            // Whoever comes next may be a branch.
            step.keeps_before = before != 0;
            step.leaves_goal = step.pair.is(what::BRANCH);
        }
        plan.find_seen_flags(vu);
        plan
    }

    /// Whether the last pair announces the end for the one after it.
    fn announces_end(&self) -> bool {
        !self.over
            && self
                .steps
                .last()
                .is_some_and(|step| step.pair.is(what::END))
    }

    /// The state for the block that follows. `next`: its first pair, if it is known.
    pub fn after(&self, next: Option<Pair>) -> Key {
        let mut key = Key::new(&self.after);
        key.before = match next {
            Some(pair) if !pair.is(what::BRANCH) => 0,
            Some(pair) => self.written & pair.integers_read,
            None => self.written,
        };
        key.slot = self.leaves_branch;
        key.ends = self.announces_end();
        key
    }

    /// Finds out which flags are seen, and drops the others.
    fn find_seen_flags(&mut self, vu: &Vu) {
        let every = vu.looks_at_status;
        let mut seen_macs: Vec<Source> = self.macs.iter().map(|(source, _)| *source).collect();
        let mut seen_clips: Vec<Source> = self.clips.iter().map(|(source, _)| *source).collect();
        // Backwards: what the next one to look, or the end of the block, will find.
        let mut mac_found = false;
        let mut clip_found = false;
        let mut drop_unseen = |lands: &mut Landing, mac_found: &mut bool, clip_found: &mut bool| {
            if !every {
                let last = lands.macs.last().copied().filter(|_| !*mac_found);
                *mac_found |= !lands.macs.is_empty();
                lands.macs = last.into_iter().collect();
            }
            seen_macs.extend(&lands.macs);
            if lands.clip.is_some() {
                if *clip_found {
                    lands.clip = None;
                }
                *clip_found = true;
            }
            seen_clips.extend(lands.clip);
        };
        drop_unseen(&mut self.last, &mut mac_found, &mut clip_found);
        for step in self.steps.iter_mut().rev() {
            if sets_clip(&step.pair) {
                clip_found = true;
            }
            if step.pair.is(what::LOOKS_AT_MAC) {
                mac_found = false;
            }
            if step.pair.is(what::LOOKS_AT_CLIP) {
                clip_found = false;
            }
            drop_unseen(&mut step.lands, &mut mac_found, &mut clip_found);
        }
        for source in seen_macs {
            if let Source::Step(i) = source {
                self.steps[i].keeps_mac = true;
            }
        }
        for source in seen_clips {
            if let Source::Step(i) = source {
                self.steps[i].keeps_clip = true;
            }
        }
    }
}

/// `fcset` puts a value there at once.
fn sets_clip(pair: &Pair) -> bool {
    !pair.is(what::NUMBER) && pair.lower >> 25 == 0x11
}

/// The integer register of which a branch right after the pair sees the old value.
fn written(pair: &Pair) -> u16 {
    let others = what::LOADS_INTEGER | what::BRANCH | what::LOOKS_AT_MAC | what::LOOKS_AT_STATUS;
    if pair.is(others | what::LOOKS_AT_CLIP) {
        0
    } else {
        pair.integer_written
    }
}
