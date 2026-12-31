//! Goes through one round of a loop without changing anything, for many rounds at once.
//!
//! It knows the first round, and assumes how registers and memory change from each round to
//! the next. If then every jump goes the same way in all rounds, nothing outside is touched,
//! and the end of a round looks as assumed, then it is so for all of them, by induction.

use crate::bus::{Bus, Look};
use crate::code::{PAGE, PIECE};
use crate::cpu::{sr, Cpu};
use crate::decode::{control, decode};
use crate::memory::{Memory, OPS, RAM};
use crate::op::{kind as k, Op};
use crate::pairs;
use crate::plain;
use crate::range::{self, Range, What, ANY, FIXED};

/// R0 to R15 and these.
pub const VALUES: usize = 20;
const MACH: usize = 16;
const MACL: usize = 17;
const PR: usize = 18;
const T: usize = 19;
/// A bit that can be anything.
const BIT: What = What::Range(0, 1);
/// The flags for divisions.
const FLAGS: u32 = sr::Q | sr::M;
/// Instructions of one round, at most.
const LONGEST: u32 = 12_000;
/// Words of memory that a round may use for itself.
const MOST_CELLS: usize = 256;
const FOUND: usize = 1024;

/// The numbers of the bits that are set.
fn ones(mut bits: u32) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        let i = bits.trailing_zeros();
        bits &= bits.wrapping_sub(1);
        (i < 32).then_some(i as usize)
    })
}

fn bits(is_set: impl Fn(usize) -> bool) -> u32 {
    (0..VALUES).fold(0, |bits, i| bits | u32::from(is_set(i)) << i)
}

pub fn values(cpu: &Cpu, t: u32) -> [u32; VALUES] {
    let mut values = [0; VALUES];
    values[..16].copy_from_slice(&cpu.r);
    [values[MACH], values[MACL], values[PR], values[T]] = [cpu.mach, cpu.macl, cpu.pr, t];
    values
}

/// Not for T, which the main loop keeps.
pub fn value_mut(cpu: &mut Cpu, i: usize) -> Option<&mut u32> {
    match i {
        MACH => Some(&mut cpu.mach),
        MACL => Some(&mut cpu.macl),
        PR => Some(&mut cpu.pr),
        _ => cpu.r.get_mut(i),
    }
}

/// The jump back that closes the loop.
pub struct Start {
    /// Behind the jump.
    pub from: usize,
    pub target: usize,
    pub time: u64,
}

pub struct Assumed {
    /// What each round adds to the registers.
    pub steps: [u32; VALUES],
    /// The same for words of memory that change.
    pub cells: Vec<(u32, u32)>,
    pub rounds: u64,
    pub period: u64,
}

/// Why it is not as assumed.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// This is no waiting, or nothing that can be understood.
    Never,
    /// Not for so many rounds.
    Fewer(u64),
    /// A register changes by this.
    Steps(usize, u32),
    /// Memory changes by this.
    Moves(u32, u32),
    /// A round has another length.
    Takes(u64),
}

/// A word of main memory.
#[derive(Clone, Copy)]
struct Cell {
    place: u32,
    value: u32,
    what: What,
    /// What was there at the beginning of the round, if that matters.
    was: Option<u32>,
}

/// Where an instruction loads or stores.
struct Access {
    is_store: bool,
    size: u32,
    address: u32,
    /// The register that is loaded or stored.
    data: usize,
    /// The register that moves on, and how far.
    moves: Option<(usize, u32)>,
}

#[derive(Clone)]
pub struct Walk {
    /// The first round. Numbers with a `What::Range` mean nothing here.
    cpu: Cpu,
    what: [What; VALUES],
    /// Those that are not `FIXED`, as bits.
    loose: u32,
    cells: Vec<Cell>,
    /// Where to find a cell, by the lower bits of its place: one more than its number.
    found: [u16; FOUND],
    /// Registers that were used before anything was written to them, and those written.
    used: u32,
    written: u32,
    /// The flags for divisions: whether they are known, were written, and used before that.
    knows_flags: bool,
    wrote_flags: bool,
    uses_flags: bool,
    /// The remainder of a division has another range if T is 0 or 1.
    remainder: Option<(usize, [What; 2])>,
    at: usize,
    /// Behind the last jump. Its time does not yet count what follows.
    came_from: usize,
    time: u64,
    rounds: u64,
    period: u64,
    /// For so many rounds the last question about T has one answer.
    fewer: u64,
    /// Only one side of a jump that goes both ways.
    is_side: bool,
    /// Instructions that were looked at.
    pub count: u32,
}

type Done = Result<(), Stop>;

impl Walk {
    pub fn new(cpu: &Cpu, t: u32, start: &Start, assumed: &Assumed) -> Self {
        let mut cpu = cpu.clone();
        cpu.t = t;
        Self {
            cpu,
            what: assumed.steps.map(What::Step),
            loose: bits(|i| assumed.steps[i] != 0),
            cells: Vec::new(),
            found: [0; FOUND],
            used: 0,
            written: 0,
            knows_flags: true,
            wrote_flags: false,
            uses_flags: false,
            remainder: None,
            at: start.target & (OPS - 1),
            came_from: start.from,
            time: start.time,
            rounds: assumed.rounds,
            period: assumed.period,
            fewer: 0,
            is_side: false,
            count: 0,
        }
    }

    /// Goes round once.
    pub fn run(
        &mut self,
        memory: &mut Memory<'_>,
        bus: &mut Bus,
        start: &Start,
        assumed: &Assumed,
    ) -> Done {
        let first = (
            values(&self.cpu, self.cpu.t),
            self.cpu.sr,
            self.cpu.pc >> 24,
        );
        let end = start.time + assumed.period;
        loop {
            self.go_to_jump(memory, bus, assumed)?;
            if self.time > end {
                return Err(Stop::Never);
            }
            let is_end = self.came_from == start.from && self.at == start.target & (OPS - 1);
            if is_end && self.is_round(first, assumed, self.time == end)? {
                return if self.time == end {
                    Ok(())
                } else {
                    Err(Stop::Takes(self.time - start.time))
                };
            }
        }
    }

    /// Whether everything is as assumed for the next round. What is written before it is
    /// used may be anything: the last round is not skipped and writes it.
    fn is_round(
        &self,
        (values, sr, bank): ([u32; VALUES], u32, u32),
        assumed: &Assumed,
        is_last: bool,
    ) -> Result<bool, Stop> {
        for (i, (&was, &step)) in values.iter().zip(&assumed.steps).enumerate() {
            let now = self.value(i);
            let is_free = self.written >> i & 1 != 0 && self.used >> i & 1 == 0;
            if is_free || now == was.wrapping_add(step) && self.what[i] == What::Step(step) {
                continue;
            }
            if !is_last {
                return Ok(false);
            }
            return Err(match self.what[i] {
                What::Step(_) if now.wrapping_sub(was) != step => {
                    Stop::Steps(i, now.wrapping_sub(was))
                }
                _ => Stop::Never,
            });
        }
        for cell in &self.cells {
            let Some(was) = cell.was else { continue };
            let step = assumed.step_of(cell.place);
            if cell.value == was.wrapping_add(step) && cell.what == What::Step(step) {
                continue;
            }
            if !is_last {
                return Ok(false);
            }
            return Err(match cell.what {
                What::Step(_) if cell.value.wrapping_sub(was) != step => {
                    Stop::Moves(cell.place, cell.value.wrapping_sub(was))
                }
                _ => Stop::Never,
            });
        }
        let is_used = |place: u32| {
            self.find(place)
                .is_some_and(|i| self.cells[i].was.is_some())
        };
        // The same goes for the flags of divisions, but only if every way through the round
        // writes them.
        let are_flags_free = self.wrote_flags && !self.uses_flags;
        let is_same = (are_flags_free || self.knows_flags && self.cpu.sr == sr)
            && (self.cpu.sr ^ sr) & !FLAGS == 0
            && self.cpu.pc >> 24 == bank
            && assumed.cells.iter().all(|&(place, _)| is_used(place));
        if is_same {
            Ok(true)
        } else {
            Err(Stop::Never)
        }
    }

    fn value(&self, i: usize) -> u32 {
        match i {
            MACH => self.cpu.mach,
            MACL => self.cpu.macl,
            PR => self.cpu.pr,
            T => self.cpu.t,
            _ => self.cpu.r[i & 15],
        }
    }

    fn set(&mut self, i: usize, value: u32, what: What) {
        match value_mut(&mut self.cpu, i) {
            Some(register) => *register = value,
            None => self.cpu.t = value,
        }
        self.wrote(i, what);
    }

    fn wrote(&mut self, i: usize, what: What) {
        self.what[i] = what;
        self.loose |= 1 << i;
        match what {
            What::Range(only, high) if only == high => {
                self.wrote(i, FIXED);
                match value_mut(&mut self.cpu, i) {
                    Some(register) => *register = only,
                    None => self.cpu.t = only,
                }
            }
            FIXED => self.loose &= !(1 << i),
            _ => {}
        }
        self.written |= 1 << i;
        if i == T || self.remainder.is_some_and(|(n, _)| n == i) {
            self.remainder = None;
        }
    }

    fn uses(&mut self, registers: u32) {
        self.used |= registers & !self.written;
    }

    /// A number that has to be the same in all rounds.
    fn fixed(&mut self, i: usize) -> Result<u32, Stop> {
        self.uses(1 << i);
        match self.what[i] {
            FIXED => Ok(self.value(i)),
            _ => Err(Stop::Never),
        }
    }

    fn range(&self, i: usize) -> Range {
        self.range_for(i, self.rounds)
    }

    fn range_for(&self, i: usize, rounds: u64) -> Range {
        self.what[i].range(self.value(i), rounds)
    }

    fn address(&self, at: usize) -> u32 {
        self.cpu.pc & 0xFF00_0000 | (at as u32 * 2) & (RAM as u32 - 1)
    }

    /// Runs up to the next place where a run begins, which the time does not count yet.
    fn go_to_jump(&mut self, memory: &mut Memory<'_>, bus: &mut Bus, assumed: &Assumed) -> Done {
        self.time += Op(memory.ops[self.at]).rest();
        self.came_from = usize::MAX;
        loop {
            self.count += 1;
            if self.count > LONGEST {
                return Err(Stop::Never);
            }
            let op = pairs::single(Op(memory.ops[self.at & (OPS - 1)]));
            let here = self.at;
            self.at += 1;
            let mut world = World {
                memory: memory.again(),
                bus,
                assumed,
                now: self.time,
            };
            match op.kind() {
                k::Bt | k::Bf | k::BtS | k::BfS => return self.branch(op, &mut world),
                k::Bra | k::Bsr => {
                    if op.kind() == k::Bsr {
                        self.set(PR, self.address(here + 2), FIXED);
                    }
                    self.instruction(op.slot(), here + 1, &mut world)?;
                    self.jump_near(here, op.distance());
                    return Ok(());
                }
                k::Braf | k::Bsrf | k::Jmp | k::Jsr | k::Rts => {
                    let back = self.address(here + 2);
                    let target = match op.kind() {
                        k::Rts => self.fixed(PR)?,
                        k::Braf | k::Bsrf => back.wrapping_add(self.fixed(op.n())?),
                        _ => self.fixed(op.n())?,
                    };
                    if matches!(op.kind(), k::Bsrf | k::Jsr) {
                        self.set(PR, back, FIXED);
                    }
                    self.instruction(op.slot(), here + 1, &mut world)?;
                    if target & 1 != 0 || !crate::run::is_code(target) {
                        return Err(Stop::Never);
                    }
                    self.cpu.pc = target;
                    self.at = target as usize % RAM / 2;
                    return Ok(());
                }
                k::PageEnd => {
                    debug_assert!(self.at.is_multiple_of(PAGE));
                    let op = decode(world.memory.opcode(here), 0);
                    if matches!(op.kind(), k::Bt | k::Bf) {
                        return self.branch(op, &mut world);
                    }
                    self.instruction(op, here, &mut world)?;
                    self.at &= OPS - 1;
                    return Ok(());
                }
                k::LdcSr | k::LdcIncSr => {
                    self.set_status(op, &mut world)?;
                    self.at &= OPS - 1;
                    return Ok(());
                }
                k::Divide => {
                    self.divide(op)?;
                    self.at = here + 2 * (op.number() >> 4) as usize;
                }
                _ => {
                    let rest = Op(world.memory.ops[self.at & (OPS - 1)]).rest();
                    world.now = world.now.saturating_sub(rest);
                    self.instruction(op, here, &mut world)?;
                }
            }
        }
    }

    /// Programs often keep interrupts away for a moment. That is no matter while none waits.
    fn set_status(&mut self, op: Op, world: &mut World<'_>) -> Done {
        const OTHERS: u32 = sr::PRIVILEGED | sr::BANK | sr::BLOCK;
        let n = op.n();
        let (value, what) = if op.kind() == k::LdcIncSr {
            let address = self.fixed(n)?;
            if address & 3 != 0 || !plain::is_main(address) {
                return Err(Stop::Never);
            }
            self.set(n, address.wrapping_add(4), FIXED);
            let cell = self.cell(address, world)?;
            (cell.value, cell.what)
        } else {
            self.uses(1 << n);
            (self.value(n), self.what[n])
        };
        // A program may not have known the flags when it kept them.
        let Some(unknown) = what.unknown_bits() else {
            return Err(Stop::Never);
        };
        if unknown & !(FLAGS | sr::T) != 0 {
            return Err(Stop::Never);
        }
        if (value ^ self.cpu.sr) & OTHERS != 0 {
            return Err(Stop::Never);
        }
        self.cpu.set_status(value);
        self.wrote(T, if unknown & sr::T == 0 { FIXED } else { BIT });
        (self.knows_flags, self.wrote_flags) = (unknown & FLAGS == 0, true);
        match world.bus.pending_interrupt() {
            Some((level, _)) if self.cpu.accepts(level) => Err(Stop::Never),
            _ => Ok(()),
        }
    }

    fn jump_near(&mut self, here: usize, distance: i32) {
        self.came_from = here + 1;
        self.at = (here + 2).wrapping_add_signed(distance as isize) & (OPS - 1);
    }

    /// The instruction behind `self.at` depends on T.
    fn branch(&mut self, op: Op, world: &mut World<'_>) -> Done {
        self.uses(1 << T);
        if self.what[T] != FIXED {
            return self.go_both_ways(op, world);
        }
        let here = self.at - 1;
        let has_slot = matches!(op.kind(), k::BtS | k::BfS);
        let jumps = (self.cpu.t != 0) == matches!(op.kind(), k::Bt | k::BtS);
        if has_slot {
            self.instruction(op.slot(), here + 1, world)?;
        }
        if jumps {
            self.jump_near(here, op.distance());
        } else {
            self.at = (here + 1 + usize::from(has_slot)) & (OPS - 1);
        }
        Ok(())
    }

    /// Some rounds jump and others do not. That is no matter if both ways soon come to the
    /// same place at the same time, as after rounding a number.
    fn go_both_ways(&mut self, op: Op, world: &mut World<'_>) -> Done {
        const FAR: usize = 6;
        let failed = Stop::Fewer(match self.fewer {
            0 => self.rounds / 2,
            fewer => fewer,
        });
        if self.is_side {
            return Err(failed);
        }
        let mut sides = [0, 1].map(|t| {
            let mut side = self.clone();
            side.is_side = true;
            side.set(T, t, FIXED);
            if let Some((i, ranges)) = self.remainder {
                side.wrote(i, ranges[t as usize]);
            }
            side
        });
        let mut places: Vec<Self> = Vec::new();
        for (i, side) in sides.iter_mut().enumerate() {
            let mut result = side.branch(op, world);
            for _ in 0..FAR {
                if result.is_err() {
                    break;
                }
                if i == 0 {
                    places.push(side.clone());
                } else if let Some(other) = places
                    .iter()
                    .find(|other| (other.at, other.time) == (side.at, side.time))
                {
                    let Some(mut joined) = side.join(other) else {
                        return Err(failed);
                    };
                    joined.is_side = false;
                    *self = joined;
                    return Ok(());
                }
                result = side.go_to_jump(&mut world.memory, world.bus, world.assumed);
            }
        }
        Err(failed)
    }

    /// What is true for both.
    fn join(&self, other: &Self) -> Option<Self> {
        let mut both = self.clone();
        for i in 0..VALUES {
            if (self.what[i], self.value(i)) != (other.what[i], other.value(i))
                || !matches!(self.what[i], What::Step(_))
            {
                both.what[i] = range::either(self.range(i), other.range(i));
            }
        }
        both.loose = bits(|i| both.what[i] != FIXED);
        both.used |= other.used;
        both.written &= other.written;
        both.remainder = None;
        both.uses_flags |= other.uses_flags;
        both.wrote_flags &= other.wrote_flags;
        both.knows_flags &= other.knows_flags && self.cpu.sr == other.cpu.sr;
        both.count = self.count.max(other.count);
        both.came_from = usize::MAX;
        if self.cells.len() != other.cells.len()
            || self.cpu.pc >> 24 != other.cpu.pc >> 24
            || (self.cpu.sr ^ other.cpu.sr) & !FLAGS != 0
        {
            return None;
        }
        for (cell, other) in both.cells.iter_mut().zip(&other.cells) {
            if cell.place != other.place || cell.was.is_some() != other.was.is_some() {
                return None;
            }
            if (cell.what, cell.value) != (other.what, other.value) {
                cell.what = range::either(
                    cell.what.range(cell.value, self.rounds),
                    other.what.range(other.value, self.rounds),
                );
            }
        }
        Some(both)
    }

    fn instruction(&mut self, op: Op, here: usize, world: &mut World<'_>) -> Done {
        if let Some(access) = self.access(op, here)? {
            return self.use_memory(access, world);
        }
        let Some((sources, targets)) = registers(op) else {
            return Err(Stop::Never);
        };
        self.uses(sources);
        // T and these flags are a part of the status.
        let is_status = op.kind() == k::Stc && op.m() as u32 == control::SR;
        let uses_flags = op.kind() == k::Div1 || is_status;
        let sets_flags = matches!(op.kind(), k::Div0U | k::Div0S);
        if uses_flags {
            self.uses_flags |= !self.wrote_flags;
        }
        let is_fixed = sources & self.loose == 0;
        let is_known = is_fixed && (!uses_flags || self.knows_flags);
        // These look at the registers as they are before.
        let asks = !is_known && targets >> T & 1 != 0;
        let answer = if asks { self.answer(op) } else { None };
        let result = if is_known { FIXED } else { self.result(op) };
        let mut t = self.cpu.t;
        plain::run::<false>(
            op,
            here,
            &mut self.cpu,
            &mut t,
            &mut world.memory.again(),
            world.bus,
            |_| 0,
        );
        self.cpu.t = t;
        if op.kind() == k::Div1 || sets_flags {
            self.knows_flags = is_known;
            self.wrote_flags |= sets_flags;
        }
        if is_known && self.remainder.is_none() {
            // Nearly always.
            self.written |= targets;
            for i in ones(targets & self.loose) {
                self.wrote(i, FIXED);
            }
            return Ok(());
        }
        for i in ones(targets) {
            if is_known {
                self.wrote(i, FIXED);
            } else if i != T {
                self.wrote(i, if i == MACH { self.upper(op) } else { result });
            } else if let Some(answer) = answer {
                self.set(T, answer.into(), FIXED);
            } else {
                self.wrote(T, BIT);
            }
        }
        Ok(())
    }

    /// The new T, if it is the same in all rounds. If not, `fewer` says for how many.
    fn answer(&mut self, op: Op) -> Option<bool> {
        let answer = self.answer_for(op, self.rounds);
        if answer.is_none() {
            let (mut low, mut high) = (0, self.rounds);
            while high - low > 1 {
                let middle = (low + high) / 2;
                if self.answer_for(op, middle).is_some() {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            self.fewer = low;
        }
        answer
    }

    fn answer_for(&self, op: Op, rounds: u64) -> Option<bool> {
        const TOP: Range = (1 << 31, 1 << 31);
        let n = || self.range_for(op.n(), rounds);
        let m = || self.range_for(op.m(), rounds);
        let signed = |range| range::signed(range);
        match op.kind() {
            k::CmpEqImm => range::equal(self.range_for(0, rounds), (op.signed(), op.signed())),
            k::CmpEq => range::equal(n(), m()),
            k::CmpHs => range::at_least(n(), m()),
            k::CmpHi => range::at_least(m(), n()).map(|is| !is),
            k::CmpGe => range::at_least(signed(n()), signed(m())),
            k::CmpGt => range::at_least(signed(m()), signed(n())).map(|is| !is),
            k::CmpPz => range::at_least(signed(n()), TOP),
            k::CmpPl => range::at_least(TOP, signed(n())).map(|is| !is),
            k::Tst if op.n() == op.m() => range::equal(n(), (0, 0)),
            k::Tst | k::TstImm => {
                let (a, b) = if op.kind() == k::Tst {
                    (op.n(), Some(op.m()))
                } else {
                    (0, None)
                };
                let (b, no_b) = match b {
                    Some(i) => (self.value(i), self.what[i].unknown_bits()?),
                    None => (op.number(), 0),
                };
                let (a, no_a) = (self.value(a), self.what[a].unknown_bits()?);
                if a & !no_a & b & !no_b != 0 {
                    Some(false)
                } else {
                    ((a | no_a) & (b | no_b) == 0).then_some(true)
                }
            }
            k::Dt => range::equal(n(), (1, 1)),
            k::Shll | k::Rotl | k::Rotcl => range::at_least(n(), TOP),
            _ => None,
        }
    }

    /// What is in the register afterwards. MACH has a function of its own.
    fn result(&self, op: Op) -> What {
        let (n, m) = (self.range(op.n()), self.range(op.m()));
        let r0 = self.range(0);
        let (is_n, is_m) = (self.what[op.n()], self.what[op.m()]);
        if let Some(unknown) = self.unknown_bits(op) {
            return What::bits(unknown);
        }
        let number = op.signed();
        let shift = |by: u32| match is_n {
            What::Step(step) => What::Step(step << by),
            _ => range::shift_left(n, by),
        };
        match op.kind() {
            k::Mov => is_m,
            k::MovT => self.what[T],
            k::StsMach => self.what[MACH],
            k::StsMacl => self.what[MACL],
            k::StsPr => self.what[PR],
            k::LdsMacl | k::LdsPr => is_n,
            k::Add => match (is_n, is_m) {
                (What::Step(a), What::Step(b)) => What::Step(a.wrapping_add(b)),
                _ => range::add(n, m),
            },
            k::AddImm => match is_n {
                What::Step(_) => is_n,
                _ if number >> 31 == 0 => range::add(n, (number, number)),
                _ => {
                    let number = number.wrapping_neg();
                    range::subtract(n, (number, number))
                }
            },
            k::Dt => match is_n {
                What::Step(_) => is_n,
                _ => range::subtract(n, (1, 1)),
            },
            k::Sub => match (is_n, is_m) {
                (What::Step(a), What::Step(b)) => What::Step(a.wrapping_sub(b)),
                _ => range::subtract(n, m),
            },
            k::Neg => range::subtract((0, 0), m),
            k::Not => What::Range(!m.1, !m.0),
            k::Shll => shift(1),
            k::Shll2 => shift(2),
            k::Shll8 => shift(8),
            k::Shll16 => shift(16),
            k::Shlr => range::shift_right(n, 1),
            k::Shlr2 => range::shift_right(n, 2),
            k::Shlr8 => range::shift_right(n, 8),
            k::Shlr16 => range::shift_right(n, 16),
            // T comes in from below.
            k::Rotcl if n.1 < 1 << 31 => {
                let t = self.range(T);
                What::Range(n.0 << 1 | t.0, n.1 << 1 | t.1)
            }
            k::Shld if is_m == FIXED && m.0 as i32 >= 0 => shift(m.0 & 31),
            k::Shld if is_m == FIXED && m.0 & 31 != 0 => range::shift_right(n, 32 - (m.0 & 31)),
            k::ExtuB if m.1 <= 0xFF => is_m,
            k::ExtuB => What::Range(0, 0xFF),
            k::ExtuW if m.1 <= 0xFFFF => is_m,
            k::ExtuW => What::Range(0, 0xFFFF),
            k::ExtsB if m.1 <= 0x7F => is_m,
            k::ExtsW if m.1 <= 0x7FFF => is_m,
            k::And => What::Range(0, n.1.min(m.1)),
            k::AndImm => What::Range(0, r0.1.min(op.number())),
            k::MulL | k::DmuluL => range::multiply(n, m).1,
            _ => ANY,
        }
    }

    /// For instructions that work on each bit, if it is known which bits are the same.
    fn unknown_bits(&self, op: Op) -> Option<u32> {
        let of = |i: usize| self.what[i].unknown_bits();
        let both = |i: usize, j: usize| Some((self.value(i), of(i)?, self.value(j), of(j)?));
        let (n, m, number) = (op.n(), op.m(), op.number());
        Some(match op.kind() {
            // A bit that is surely 0 on one side makes the other one unimportant.
            k::And => {
                let (a, no_a, b, no_b) = both(n, m)?;
                no_a & (b | no_b) | no_b & (a | no_a)
            }
            k::Or => {
                let (a, no_a, b, no_b) = both(n, m)?;
                no_a & (!b | no_b) | no_b & (!a | no_a)
            }
            k::Xor => of(n)? | of(m)?,
            k::Not => of(m)?,
            k::AndImm => of(0)? & number,
            k::OrImm => of(0)? & !number,
            k::XorImm => of(0)?,
            k::ExtuB => of(m)? & 0xFF,
            k::ExtuW => of(m)? & 0xFFFF,
            k::Shlr => of(n)? >> 1,
            k::Shlr2 => of(n)? >> 2,
            k::Shlr8 => of(n)? >> 8,
            k::Shlr16 => of(n)? >> 16,
            k::Shll => of(n)? << 1,
            k::Shll2 => of(n)? << 2,
            k::Shll8 => of(n)? << 8,
            k::Shll16 => of(n)? << 16,
            k::Stc => {
                let flags = if self.knows_flags { 0 } else { FLAGS };
                flags | u32::from(self.what[T] != FIXED)
            }
            _ => return None,
        })
    }

    fn upper(&self, op: Op) -> What {
        match op.kind() {
            k::LdsMach => self.what[op.n()],
            k::DmuluL => range::multiply(self.range(op.n()), self.range(op.m())).0,
            _ => ANY,
        }
    }

    /// Many steps of a division. With all 32 digits, as compilers divide, the result is known.
    fn divide(&mut self, op: Op) -> Done {
        let (n, m, low) = (op.n(), op.m(), (op.number() & 15) as usize);
        let count = op.number() >> 4;
        self.uses(1 << n | 1 << m | 1 << low | 1 << T);
        self.uses_flags |= !self.wrote_flags;
        let is_zero = |i: usize| self.what[i] == FIXED && self.value(i) == 0;
        let divisor = self.value(m);
        let is_whole = count == 32
            && self.knows_flags
            && self.cpu.sr & (sr::Q | sr::M) == 0
            && is_zero(n)
            && is_zero(T)
            && self.what[m] == FIXED
            && (1..=1 << 31).contains(&divisor);
        let is_fixed = [n, m, low, T].iter().all(|&i| self.what[i] == FIXED) && self.knows_flags;
        let number = self.range(low);
        self.cpu.t = self.cpu.divide(n, m, low, count, self.cpu.t);
        let digits = if is_fixed {
            FIXED
        } else if is_whole {
            // The last digit is still in T.
            What::Range((number.0 / divisor) >> 1, (number.1 / divisor) >> 1)
        } else {
            ANY
        };
        self.knows_flags = is_fixed;
        self.wrote(low, digits);
        self.wrote(n, if is_fixed { FIXED } else { ANY });
        self.wrote(T, if is_fixed { FIXED } else { BIT });
        if is_whole && !is_fixed {
            // Without a last digit, the divisor has been taken away once too often.
            let missing = What::Range(divisor.wrapping_neg(), u32::MAX);
            self.remainder = Some((n, [missing, What::Range(0, divisor - 1)]));
            self.fewer = 0;
        }
        Ok(())
    }

    fn access(&mut self, op: Op, here: usize) -> Result<Option<Access>, Stop> {
        let (n, m, number) = (op.n(), op.m(), op.number());
        // Size, whether it stores, the base, the register that is added, a number, the data.
        const GBR: usize = 99;
        const NONE: usize = 98;
        let (size, is_store, base, index, number, data) = match op.kind() {
            k::LoadPcW | k::LoadPcL => {
                let (size, mask) = if op.kind() == k::LoadPcW {
                    (2, !1)
                } else {
                    (4, !3)
                };
                let address = (self.address(here).wrapping_add(4) & mask).wrapping_add(number);
                return Ok(Some(Access {
                    is_store: false,
                    size,
                    address: address & 0x00FF_FFFF | 0x0C00_0000,
                    data: n,
                    moves: None,
                }));
            }
            k::LoadB | k::LoadIncB => (1, false, m, NONE, 0, n),
            k::LoadW | k::LoadIncW => (2, false, m, NONE, 0, n),
            k::LoadL | k::LoadIncL => (4, false, m, NONE, 0, n),
            k::LoadAtB => (1, false, m, NONE, number, 0),
            k::LoadAtW => (2, false, m, NONE, number, 0),
            k::LoadAtL => (4, false, m, NONE, number, n),
            k::LoadIndexB => (1, false, m, 0, 0, n),
            k::LoadIndexW => (2, false, m, 0, 0, n),
            k::LoadIndexL => (4, false, m, 0, 0, n),
            k::LoadGbrB => (1, false, GBR, NONE, number, 0),
            k::LoadGbrW => (2, false, GBR, NONE, number, 0),
            k::LoadGbrL => (4, false, GBR, NONE, number, 0),
            k::LdsIncMach => (4, false, n, NONE, 0, MACH),
            k::LdsIncMacl => (4, false, n, NONE, 0, MACL),
            k::LdsIncPr => (4, false, n, NONE, 0, PR),
            k::StoreB => (1, true, n, NONE, 0, m),
            k::StoreW => (2, true, n, NONE, 0, m),
            k::StoreL => (4, true, n, NONE, 0, m),
            k::StoreDecB => (1, true, n, NONE, 1_u32.wrapping_neg(), m),
            k::StoreDecW => (2, true, n, NONE, 2_u32.wrapping_neg(), m),
            k::StoreDecL => (4, true, n, NONE, 4_u32.wrapping_neg(), m),
            k::StsDecMach => (4, true, n, NONE, 4_u32.wrapping_neg(), MACH),
            k::StsDecMacl => (4, true, n, NONE, 4_u32.wrapping_neg(), MACL),
            k::StsDecPr => (4, true, n, NONE, 4_u32.wrapping_neg(), PR),
            k::StoreAtB => (1, true, m, NONE, number, 0),
            k::StoreAtW => (2, true, m, NONE, number, 0),
            k::StoreAtL => (4, true, n, NONE, number, m),
            k::StoreIndexB => (1, true, n, 0, 0, m),
            k::StoreIndexW => (2, true, n, 0, 0, m),
            k::StoreIndexL => (4, true, n, 0, 0, m),
            k::StoreGbrB => (1, true, GBR, NONE, number, 0),
            k::StoreGbrW => (2, true, GBR, NONE, number, 0),
            k::StoreGbrL => (4, true, GBR, NONE, number, 0),
            _ => return Ok(None),
        };
        let mut address = number;
        for part in [base, index] {
            address = address.wrapping_add(match part {
                GBR => self.cpu.gbr,
                NONE => 0,
                i => self.fixed(i)?,
            });
        }
        let moves = match op.kind() {
            k::LoadIncB | k::LoadIncW | k::LoadIncL => Some((m, size)),
            k::LdsIncMach | k::LdsIncMacl | k::LdsIncPr => Some((n, size)),
            k::StoreDecB | k::StoreDecW | k::StoreDecL => Some((n, number)),
            k::StsDecMach | k::StsDecMacl | k::StsDecPr => Some((n, number)),
            _ => None,
        };
        Ok(Some(Access {
            is_store,
            size,
            address,
            data,
            moves,
        }))
    }

    fn use_memory(&mut self, access: Access, world: &mut World<'_>) -> Done {
        let (size, address, data) = (access.size, access.address, access.data);
        if address & (size - 1) != 0 {
            return Err(Stop::Never);
        }
        let is_main = plain::is_main(address);
        if access.is_store {
            self.uses(1 << data);
            let (value, what) = (self.value(data), self.what[data]);
            if !is_main {
                return Err(Stop::Never);
            }
            self.store(address, size, value, what, world)?;
            if let Some((i, by)) = access.moves {
                self.set(i, self.value(i).wrapping_add(by), FIXED);
            }
            return Ok(());
        }
        if let Some((i, by)) = access.moves {
            self.set(i, self.value(i).wrapping_add(by), FIXED);
        }
        let (value, what) = if is_main {
            let cell = self.cell(address, world)?;
            (cell.value >> (8 * (address & 3)), cell.what)
        } else {
            let last = world.now + self.rounds * self.period;
            match world
                .bus
                .look_at(world.memory.again(), address, size, world.now, last)
            {
                Look::Same(value) => (value, FIXED),
                Look::Between(low, high) => (high, What::Range(low, high)),
                Look::SameUntil(time) => {
                    return Err(Stop::Fewer((time - world.now - 1) / self.period));
                }
                Look::Unknown => return Err(Stop::Never),
            }
        };
        let (value, what) = match size {
            4 => (value, what),
            _ if what != FIXED => (value, ANY),
            1 => (value as i8 as u32, FIXED),
            _ => (value as i16 as u32, FIXED),
        };
        self.set(data, value, what);
        Ok(())
    }

    /// The word of memory with this address, which is used now.
    fn cell(&mut self, address: u32, world: &World<'_>) -> Result<Cell, Stop> {
        let place = address & (RAM as u32 - 4);
        if let Some(i) = self.find(place) {
            return Ok(self.cells[i]);
        }
        let value = world.memory.read32(place);
        let cell = Cell {
            place,
            value,
            what: What::Step(world.assumed.step_of(place)),
            was: Some(value),
        };
        self.add(cell)?;
        Ok(cell)
    }

    /// The number of the cell for a place in memory.
    fn find(&self, place: u32) -> Option<usize> {
        let mut at = place as usize / 4 % FOUND;
        while self.found[at] != 0 {
            let i = usize::from(self.found[at]) - 1;
            if self.cells[i].place == place {
                return Some(i);
            }
            at = (at + 1) % FOUND;
        }
        None
    }

    fn add(&mut self, cell: Cell) -> Done {
        if self.cells.len() >= MOST_CELLS {
            return Err(Stop::Never);
        }
        self.cells.push(cell);
        let mut at = cell.place as usize / 4 % FOUND;
        while self.found[at] != 0 {
            at = (at + 1) % FOUND;
        }
        self.found[at] = self.cells.len() as u16;
        Ok(())
    }

    fn store(
        &mut self,
        address: u32,
        size: u32,
        value: u32,
        what: What,
        world: &World<'_>,
    ) -> Done {
        let place = address & (RAM as u32 - 4);
        let (value, what) = if size == 4 {
            (value, what)
        } else {
            let cell = self.cell(address, world)?;
            let shift = 8 * (address & 3);
            let mask = ((1 << (8 * size)) - 1) << shift;
            let is_known = what == FIXED && cell.what == FIXED;
            (
                cell.value & !mask | value << shift & mask,
                if is_known { FIXED } else { ANY },
            )
        };
        let is_new = what != FIXED || value != world.memory.read32(place);
        if is_new && world.memory.marks[place as usize / PIECE] != 0 {
            // This may be the program.
            return Err(Stop::Never);
        }
        if let Some(i) = self.find(place) {
            let cell = &mut self.cells[i];
            (cell.value, cell.what) = (value, what);
            return Ok(());
        }
        self.add(Cell {
            place,
            value,
            what,
            was: None,
        })
    }
}

impl Assumed {
    fn step_of(&self, place: u32) -> u32 {
        let cell = self.cells.iter().find(|cell| cell.0 == place);
        cell.map_or(0, |cell| cell.1)
    }
}

/// Everything around the processor.
struct World<'a> {
    memory: Memory<'a>,
    bus: &'a mut Bus,
    assumed: &'a Assumed,
    /// The time behind the instruction.
    now: u64,
}

/// Registers that an instruction uses, and those that it changes. Only for instructions that
/// touch nothing else, but for the flags of divisions.
fn registers(op: Op) -> Option<(u32, u32)> {
    let (n, m, t) = (1 << op.n(), 1 << op.m(), 1 << T);
    Some(match op.kind() {
        k::Nop | k::Ocb => (0, 0),
        k::MovImm => (0, n),
        k::Mov | k::SwapB | k::SwapW | k::Neg | k::Not => (m, n),
        k::ExtsB | k::ExtsW | k::ExtuB | k::ExtuW => (m, n),
        k::MovT => (t, n),
        k::MovA => (0, 1),
        // The result does not depend on the register.
        k::Sub | k::Xor if n == m => (0, n),
        k::Xtrct | k::Add | k::Sub | k::And | k::Or | k::Xor | k::Shad | k::Shld => (n | m, n),
        k::AddImm | k::Shll2 | k::Shlr2 | k::Shll8 | k::Shlr8 | k::Shll16 | k::Shlr16 => (n, n),
        k::AddC | k::SubC => (n | m | t, n | t),
        k::AddV | k::SubV => (n | m, n | t),
        k::NegC => (m | t, n | t),
        k::CmpEqImm | k::TstImm => (1, t),
        k::CmpEq | k::CmpHs | k::CmpGe | k::CmpHi | k::CmpGt | k::CmpStr | k::Tst => (n | m, t),
        k::CmpPz | k::CmpPl => (n, t),
        k::Dt | k::Rotl | k::Rotr | k::Shll | k::Shlr | k::Shar => (n, n | t),
        k::Rotcl | k::Rotcr => (n | t, n | t),
        k::AndImm | k::OrImm | k::XorImm => (1, 1),
        k::MulL | k::MulsW | k::MuluW => (n | m, 1 << MACL),
        k::DmulsL | k::DmuluL => (n | m, 1 << MACL | 1 << MACH),
        k::StsMach => (1 << MACH, n),
        k::StsMacl => (1 << MACL, n),
        k::StsPr => (1 << PR, n),
        k::LdsMach => (n, 1 << MACH),
        k::LdsMacl => (n, 1 << MACL),
        k::LdsPr => (n, 1 << PR),
        k::ClrT | k::SetT | k::Div0U => (0, t),
        k::Div0S => (n | m, t),
        k::Div1 => (n | m | t, n | t),
        k::Stc if op.m() as u32 == control::SR => (t, n),
        k::Stc => (0, n),
        _ => return None,
    })
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;
