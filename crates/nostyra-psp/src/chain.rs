//! Runs instructions with a function for each kind, each of which goes on to the next one's.
//! The main loop would come back to one place after every instruction, look there what is next
//! and jump from there; that takes longer than what most instructions do.
//!
//! The compiler makes the functions of [`plain::run`], and jumps from one to the next: they
//! have the same parameters, few enough for registers on every computer. WebAssembly has no
//! such jumps, there the main loop does all. It also does what is rare, everywhere.

use nostyra_core_kit::functions_by_number;

use crate::bus::Bus;
use crate::cpu::{reg, Cpu};
use crate::fpu::CONDITION;
use crate::memory::{in_ram, Memory, OPS};
use crate::op::{is_late, kind as k, Op, EARLY_AND_LATE};
use crate::pairs::{parts, KINDS};
use crate::plain::{self, decide, After};
use crate::run::address;

/// What instructions reach besides the processor.
pub struct Around<'a> {
    pub memory: Memory<'a>,
    pub bus: &'a mut Bus,
    /// The time at the end of the run.
    pub time: u64,
    pub limit: u64,
    /// Where the jump goes whose slot runs, or ran.
    pub target: u32,
}

/// Where a chain has ended: the number of an instruction in the lower half, and [`Why`].
pub struct End(u64);

/// Why a chain has ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// The main loop has to run this instruction.
    NotHere,
    /// The program has jumped to it, and a run begins there.
    Jumped,
    /// It has jumped to [`Around::target`].
    Far,
    /// Only without optimization: it goes on here.
    Step,
}

impl End {
    #[inline(always)]
    fn new(at: usize, why: Why) -> Self {
        Self((at & (OPS - 1)) as u64 | (why as u64) << 32)
    }
    #[inline(always)]
    pub fn at(&self) -> usize {
        self.0 as u32 as usize
    }
    #[inline(always)]
    pub fn why(&self) -> Why {
        match self.0 >> 32 {
            0 => Why::NotHere,
            1 => Why::Jumped,
            2 => Why::Far,
            _ => Why::Step,
        }
    }
}

/// Runs an instruction, of whose number only the lowest bits count, and those behind it.
type Step = fn(&mut Cpu, &mut Around<'_>, usize, Op) -> End;

/// Runs instructions from `at` on, until there is something for the main loop.
#[inline(always)]
pub fn run(cpu: &mut Cpu, around: &mut Around<'_>, at: usize) -> End {
    let op = Op(around.memory.ops[at & (OPS - 1)]);
    STEPS[usize::from(op.kind()) % 256](cpu, around, at, op)
}

/// Goes on behind an instruction.
#[inline(always)]
fn go_on(cpu: &mut Cpu, around: &mut Around<'_>, at: usize) -> End {
    if cfg!(debug_assertions) {
        // Without optimization, steps call each other, and that must end somewhere.
        return End::new(at, Why::Step);
    }
    run(cpu, around, at)
}

/// Goes on where a run begins.
#[inline(always)]
fn enter(cpu: &mut Cpu, around: &mut Around<'_>, at: usize) -> End {
    let op = Op(around.memory.ops[at & (OPS - 1)]);
    if cfg!(debug_assertions) || is_late(op.kind()) {
        return End::new(at, Why::Jumped);
    }
    around.time += op.rest();
    STEPS[usize::from(op.kind()) % 256](cpu, around, at, op)
}

/// An instruction, or two of them if `KIND` is a pair.
fn step<const KIND: u16>(cpu: &mut Cpu, around: &mut Around<'_>, at: usize, op: Op) -> End {
    let [first, second] = const { parts(KIND) };
    if first == k::Slot {
        return slot_jump(cpu, around, at, op);
    }
    if const { is_jump(parts(KIND)[0]) } {
        return jump(first, cpu, around, at, op);
    }
    match one::<true>(first, cpu, around, at, op) {
        After::Nothing => {}
        After::Rare => return rare::<KIND, 0>(cpu, around, at, op),
        _ => return End::new(at, Why::NotHere),
    }
    let at = at + 1;
    if second == k::Undecoded {
        return go_on(cpu, around, at);
    }
    let op = Op(around.memory.ops[at & (OPS - 1)]);
    if const { is_jump(parts(KIND)[1]) } {
        return jump(second, cpu, around, at, op);
    }
    match one::<true>(second, cpu, around, at, op) {
        After::Nothing => go_on(cpu, around, at + 1),
        After::Rare => rare::<KIND, 1>(cpu, around, at, op),
        _ => End::new(at, Why::NotHere),
    }
}

/// One of the two instructions of `step`, when it uses other memory than the main one. That is
/// in a function of its own because calls need room for registers.
#[inline(never)]
fn rare<const KIND: u16, const PART: usize>(
    cpu: &mut Cpu,
    around: &mut Around<'_>,
    at: usize,
    op: Op,
) -> End {
    one::<false>(const { parts(KIND)[PART] }, cpu, around, at, op);
    go_on(cpu, around, at + 1)
}

/// Runs an instruction of this kind.
#[inline(always)]
fn one<const QUICK: bool>(
    kind: u16,
    cpu: &mut Cpu,
    around: &mut Around<'_>,
    at: usize,
    op: Op,
) -> After {
    let Around { memory, bus, .. } = around;
    let after = plain::run::<QUICK>(op.with_kind(kind), at + 1, cpu, memory, bus);
    if after == After::Nothing {
        bus.profile.count(kind);
    }
    after
}

/// The jumps that `jump` knows.
const fn is_jump(kind: u16) -> bool {
    kind >= k::Beq && kind <= k::JalrLate
}

/// Runs a jump. Leaves it to the main loop if its time is up or if there is nothing where it
/// goes.
#[inline(always)]
fn jump(kind: u16, cpu: &mut Cpu, around: &mut Around<'_>, at: usize, op: Op) -> End {
    // The instruction behind an early jump is left out. The place of a late one is behind that
    // of the jump in the program.
    let (early, behind, base) = if is_late(kind) {
        (kind - EARLY_AND_LATE, at + 1, at)
    } else {
        (kind, at + 2, at + 1)
    };
    let (s, t) = (cpu.r[op.s()], cpu.r[op.t()]);
    let is_set = cpu.fcr31 & CONDITION != 0;
    let jumps = match early {
        k::Beq => s == t,
        k::Bne => s != t,
        k::Beqz => s == 0,
        k::Bnez => s != 0,
        k::Blez => s as i32 <= 0,
        k::Bgtz => s as i32 > 0,
        k::Bltz => (s as i32) < 0,
        k::Bgez => s as i32 >= 0,
        k::Bc1f => !is_set,
        k::Bc1t => is_set,
        _ => true,
    };
    if !jumps {
        around.bus.profile.count(kind);
        return enter(cpu, around, behind);
    }
    if around.time >= around.limit {
        return End::new(at, Why::NotHere);
    }
    let target = match early {
        k::J | k::Jal => op.value() as usize,
        k::Jr | k::Jalr => match in_ram(s, 4) {
            Some(place) if s & 3 == 0 => place / 4,
            _ => return End::new(at, Why::NotHere),
        },
        _ => base.wrapping_add_signed(op.number() as i32 as isize),
    };
    if early == k::Jal {
        cpu.r[reg::RA] = address(behind);
    } else if early == k::Jalr {
        cpu.r[op.d()] = address(behind);
    }
    around.bus.profile.count(kind);
    enter(cpu, around, target)
}

/// Whether an instruction may be in the slot of a jump here, or a pair may begin with it.
#[inline(always)]
fn fits_slot(kind: u16) -> bool {
    kind.wrapping_sub(1) < k::Cache || kind > k::LAST
}

/// A jump that runs the instruction behind it by itself, before it goes on.
#[inline(always)]
fn slot_jump(cpu: &mut Cpu, around: &mut Around<'_>, at: usize, op: Op) -> End {
    let slot = Op(around.memory.ops[(at + 1) & (OPS - 1)]);
    if !fits_slot(slot.kind()) {
        return End::new(at, Why::NotHere);
    }
    around.bus.profile.count(k::Slot);
    let here = address(at);
    let (target, always) = decide(cpu, op.value(), here);
    around.target = target.unwrap_or(here.wrapping_add(8));
    if target.is_none() && !always {
        return go_to_target(cpu, around, at);
    }
    SLOTS[usize::from(slot.kind()) % 256](cpu, around, at + 1, slot)
}

/// The instruction in the slot, or the first one of a pair.
fn slot<const KIND: u16>(cpu: &mut Cpu, around: &mut Around<'_>, at: usize, op: Op) -> End {
    match one::<true>(const { parts(KIND)[0] }, cpu, around, at, op) {
        After::Nothing => go_to_target(cpu, around, at),
        _ => rare_slot::<KIND>(cpu, around, at, op),
    }
}

#[inline(never)]
fn rare_slot<const KIND: u16>(cpu: &mut Cpu, around: &mut Around<'_>, at: usize, op: Op) -> End {
    one::<false>(const { parts(KIND)[0] }, cpu, around, at, op);
    // If this has changed code: that is decoded anew at the target.
    go_to_target(cpu, around, at)
}

#[inline(always)]
fn go_to_target(cpu: &mut Cpu, around: &mut Around<'_>, at: usize) -> End {
    let target = around.target;
    match in_ram(target, 4) {
        Some(place) if around.time < around.limit && target & 3 == 0 => {
            enter(cpu, around, place / 4)
        }
        _ => End::new(at, Why::Far),
    }
}

const _: () = assert!(KINDS <= 256);
static STEPS: [Step; 256] = functions_by_number!(Step, step);
/// By the kind of the instruction in the slot.
static SLOTS: [Step; 256] = functions_by_number!(Step, slot);
