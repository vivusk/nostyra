//! Makes the actions of a block out of its plan.

use super::{actions, Action, Block, Blocks, Exit, Run, OWN};
use crate::vu::lower::{FCSET, FSSET};
use crate::vu::pair::{what, Pair, Word};
use crate::vu::plan::{End, Landing, Plan, Source, Step};
use crate::vu::upper::{Kind, Second, Upper};
use crate::vu::Vu;

/// Which fields of the registers are surely numbers in range, as `Word::fields`.
struct Clean {
    vf: [u8; 32],
    acc: u8,
    q: bool,
    i: bool,
}

impl Clean {
    fn new() -> Self {
        let mut vf = [0; 32];
        vf[0] = 15;
        Self {
            vf,
            acc: 0,
            q: false,
            i: false,
        }
    }

    fn set(&mut self, number: u8, fields: u8, clean: u8) {
        if number != 0 {
            let all = &mut self.vf[number as usize & 31];
            *all = *all & !fields | clean & fields;
        }
    }

    /// Whether everything that a calculation reads is.
    fn covers(&self, upper: &Upper, fields: u8) -> bool {
        let t = self.vf[upper.t as usize & 31];
        let second = match upper.second {
            Second::Whole => t & fields == fields,
            Second::Field(place) => t & 8 >> place != 0,
            Second::Quotient => self.q,
            Second::Number => self.i,
        };
        let sums = matches!(upper.kind, Kind::AddProduct | Kind::SubtractProduct);
        second
            && self.vf[upper.s as usize & 31] & fields == fields
            && (!sums || self.acc & fields == fields)
    }

    /// Takes note of what an upper instruction writes.
    fn calculated(&mut self, upper: &Upper, d: u8, fields: u8, covered: bool) {
        let clean = match upper.kind {
            Kind::ToInteger => 0,
            Kind::Size => self.vf[upper.s as usize & 31],
            Kind::Larger | Kind::Smaller if !covered => 0,
            _ => 15,
        };
        if upper.accumulator {
            self.acc = self.acc & !fields | clean & fields;
        } else {
            self.set(d, fields, clean);
        }
    }

    /// And a lower one.
    fn lowered(&mut self, pair: &Pair) {
        let op = Word(pair.lower);
        let from = self.vf[op.fs()];
        let clean = match pair.below {
            112 => from,
            // Each field gets its neighbour's.
            113 => from << 1 | from >> 3 & 1,
            _ => 0,
        };
        let (number, fields) = pair.writes[1];
        self.set(number, fields, clean & 15);
    }
}

fn in_range(bits: u32) -> bool {
    !matches!(bits >> 23 & 0xFF, 0 | 0xFF)
}

fn place(source: Source) -> u8 {
    match source {
        Source::Old(n) => n as u8,
        Source::Step(i) => (OWN + i) as u8,
    }
}

const fn plain(run: Run) -> Action {
    Action {
        run,
        word: 0,
        d: 0,
        s: 0,
        t: 0,
        more: 0,
    }
}

fn from(run: Run, s: u8) -> Action {
    Action { s, ..plain(run) }
}

fn to(run: Run, d: u8) -> Action {
    Action { d, ..plain(run) }
}

fn land(list: &mut Vec<Action>, lands: &Landing) {
    if lands.q {
        list.push(plain(actions::land_q));
    }
    if lands.p {
        list.push(plain(actions::land_p));
    }
    for source in &lands.macs {
        list.push(from(actions::land_mac, place(*source)));
    }
    if let Some(source) = lands.clip {
        list.push(from(actions::land_clip, place(source)));
    }
}

fn upper(list: &mut Vec<Action>, clean: &mut Clean, i: usize, step: &Step) {
    let pair = &step.pair;
    let op = Word(pair.upper);
    if pair.is(what::CLIPS) {
        let mut action = from(actions::clip, (OWN + i) as u8);
        action.word = op.0;
        return list.push(action);
    }
    let above = &pair.above;
    if above.kind == Kind::Nothing {
        return;
    }
    let (d, fields) = (pair.writes[0].0, op.fields() as u8);
    let covered = clean.covers(above, fields);
    clean.calculated(above, d, fields, covered);
    let nowhere = d == 0 && !above.accumulator;
    if !nowhere {
        list.push(actions::upper(above, op, d, covered));
    }
    if step.keeps_mac {
        list.push(actions::mac_action(above, op, d, OWN + i));
    }
}

fn lower(list: &mut Vec<Action>, clean: &mut Clean, step: &Step) {
    let pair = &step.pair;
    let op = Word(pair.lower);
    let mut action = Action {
        word: op.0,
        d: pair.integer_written.trailing_zeros() as u8 & 15,
        ..plain(actions::number)
    };
    if pair.is(what::NUMBER) {
        clean.i = in_range(op.0);
        return list.push(action);
    }
    if pair.is(what::BRANCH) {
        action.run = if step.leaves_goal {
            actions::branch::<true>
        } else {
            actions::branch::<false>
        };
        [action.d, action.more] = (step.pc as u16).to_le_bytes();
        [action.s, action.t] = step.sees_before.to_le_bytes();
        return list.push(action);
    }
    let run = if pair.is(what::LOOKS_AT_MAC | what::LOOKS_AT_STATUS | what::LOOKS_AT_CLIP) {
        Some(actions::look_at_flags as Run)
    } else if pair.is(what::DIVIDES) {
        Some(actions::divide as Run)
    } else if pair.is(what::ELEMENTARY) {
        Some(actions::function as Run)
    } else {
        match pair.below {
            FCSET => Some(actions::apart::<FCSET> as Run),
            FSSET => Some(actions::apart::<FSSET> as Run),
            164 => Some(actions::apart::<164> as Run),
            172 => Some(actions::apart::<172> as Run),
            kind => actions::lower(kind),
        }
    };
    if let Some(run) = run {
        action.run = run;
        list.push(action);
    }
    clean.lowered(pair);
}

fn pair(list: &mut Vec<Action>, clean: &mut Clean, i: usize, step: &Step) {
    let pair = &step.pair;
    if step.keeps_before && pair.integer_written != 0 {
        let number = pair.integer_written.trailing_zeros() as u8;
        list.push(to(actions::before, number));
    }
    let [u0, u1, l0, l1] = pair.reads;
    let [above, below] = pair.writes;
    let reads = |uses: [(u8, u8); 2], (number, fields): (u8, u8)| {
        fields != 0 && uses.iter().any(|(n, read)| *n == number && *read != 0)
    };
    // Both read what was there before; the upper one writes last.
    if !pair.is(what::NUMBER | what::CLIPS) && !reads([u0, u1], below) {
        lower(list, clean, step);
        return upper(list, clean, i, step);
    }
    let same = above.1 != 0 && above.0 == below.0 && below.1 != 0;
    if !same && !reads([l0, l1], above) {
        upper(list, clean, i, step);
        return lower(list, clean, step);
    }
    list.push(to(actions::save, above.0));
    upper(list, clean, i, step);
    list.push(to(actions::swap, above.0));
    lower(list, clean, step);
    list.push(Action {
        more: above.1,
        ..to(actions::merge, above.0)
    });
    // Not worth to be followed any further.
    clean.set(above.0, 15, 0);
}

impl Blocks {
    pub(super) fn build(&mut self, vu: &mut Vu, key: u32, pc: u32) -> Block {
        let key = self.keys[key as usize];
        let plan = Plan::new(vu, pc, &key);
        let pairs = vu.code.len() / 8;
        let last_pc = pairs as u32 - 1;
        let mut list = Vec::new();
        let mut clean = Clean::new();
        for (i, step) in plan.steps.iter().enumerate() {
            land(&mut list, &step.lands);
            clean.q |= step.lands.q;
            pair(&mut list, &mut clean, i, step);
        }
        land(&mut list, &plan.last);
        let mut keep = Vec::new();
        for (run, flags) in [
            (actions::keep_mac as Run, &plan.macs),
            (actions::keep_clip as Run, &plan.clips),
        ] {
            for (source, at) in flags {
                let d = (at - plan.cycles) as u8;
                keep.push(Action {
                    d,
                    ..from(run, place(*source))
                });
            }
        }
        let mut finish = Vec::new();
        let all = Landing {
            q: plan.q_waits,
            p: plan.p_waits,
            macs: plan.macs.iter().map(|(source, _)| *source).collect(),
            clip: plan.clips.last().map(|(source, _)| *source),
        };
        land(&mut finish, &all);
        let mut exit = |pc: u32| Exit {
            pc,
            key: self.number(&plan.after(Some(vu.pair(pc))), pairs),
            block: None,
        };
        let after = exit((plan.steps.last().map_or(0, |step| step.pc) + 1) & last_pc);
        let branch = match plan.end {
            End::Branch(i) => {
                let (op, pc) = (Word(plan.steps[i].pair.lower), plan.steps[i].pc);
                let by_register = matches!(op.0 >> 25, 0x24 | 0x25);
                (!by_register).then(|| exit(pc.wrapping_add(1).wrapping_add(op.near()) & last_pc))
            }
            _ => None,
        };
        Block {
            actions: list.into(),
            cycles: plan.cycles,
            over: plan.over,
            looks_at_time: plan.looks_at_time,
            keep: keep.into(),
            finish: finish.into(),
            after,
            branch,
            any: self.number(&plan.after(None), pairs),
            waiting: plan.end == End::Waiting,
        }
    }
}
