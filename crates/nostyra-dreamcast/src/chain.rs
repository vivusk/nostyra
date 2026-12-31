//! Runs plain instructions with a function for each kind, each of which goes on to the next
//! one's. The main loop would come back to one place after every instruction, look there what
//! is next and jump from there; that takes longer than what most instructions do.
//!
//! The compiler makes the functions of [`plain::run`], and jumps from one to the next: they
//! have the same parameters, few enough for registers on every computer. WebAssembly has no
//! such jumps, there the main loop does all. It also does what is rare, everywhere.

use nostyra_core_kit::functions_by_number;

use crate::cpu::Cpu;
use crate::memory::{Memory, OPS, RAM};
use crate::op::{kind as k, Op};
use crate::pairs::parts;
use crate::plain::{self, After};
use crate::run::{is_code, Around};

/// Where a program is: the number of the instruction. Only the lowest bits count.
///
/// T is not in here but in `cpu.t`: the computer fetches the next instruction with this
/// number, and that must not wait for the numbers that a program compares.
#[derive(Clone, Copy)]
pub struct Place(u64);

impl Place {
    #[inline(always)]
    pub fn new(at: usize) -> Self {
        Self(at as u64)
    }
    #[inline(always)]
    pub fn at(self) -> usize {
        self.0 as usize & (OPS - 1)
    }
    #[inline(always)]
    fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Where a chain has ended, and why.
pub struct End(u64);

impl End {
    #[inline(always)]
    fn new(place: Place, after: After) -> Self {
        Self(place.at() as u64 | (after as u64) << 32)
    }
    #[inline(always)]
    pub fn place(&self) -> Place {
        Place(self.0 & u64::from(u32::MAX))
    }
    /// With [`After::Nothing`] the program has jumped, and the next run begins. With
    /// [`After::NotPlain`] the main loop has to run the next instruction.
    #[inline(always)]
    pub fn after(&self) -> After {
        match self.0 >> 32 {
            0 => After::Nothing,
            1 => After::NewCode,
            2 => After::Look,
            _ => After::NotPlain,
        }
    }
}

type Step = fn(&mut Cpu, &mut Around<'_>, Place, Op) -> End;

/// Runs instructions from `place` on, up to a jump that is taken or to something that the
/// main loop has to do. `bus.run_ends` is the time at the end of the run.
#[inline(always)]
pub fn run(cpu: &mut Cpu, around: &mut Around<'_>, place: Place) -> End {
    let op = Op(around.memory.ops[place.at()]);
    STEPS[usize::from(op.kind())](cpu, around, place, op)
}

/// The kind itself, if it is no pair.
const fn first_of(kind: u8) -> u8 {
    match parts(kind)[0] {
        Some(first) => first,
        None => kind,
    }
}

/// An instruction, or two of them if `KIND` is a pair.
fn step<const KIND: u8>(cpu: &mut Cpu, around: &mut Around<'_>, place: Place, op: Op) -> End {
    let (first, second) = const { (first_of(KIND), parts(KIND)[1]) };
    let Some(second) = second else {
        return if is_jump(first) {
            jump::<ANY>(first, cpu, around, place, op)
        } else {
            match one::<true>(first, cpu, around, place, op) {
                (After::Nothing, place) => run(cpu, around, place),
                (After::Rare, _) => rare::<KIND, 0>(cpu, around, place, op),
                (after, place) => End::new(place, after),
            }
        };
    };
    let place = match one::<true>(first, cpu, around, place, op) {
        (After::Nothing, place) => place,
        (After::Rare, _) => return rare::<KIND, 0>(cpu, around, place, op),
        (after, place) => return End::new(place, after),
    };
    let op = Op(around.memory.ops[place.at()]);
    if is_jump(second) {
        return jump::<ANY>(second, cpu, around, place, op);
    }
    match one::<true>(second, cpu, around, place, op) {
        (After::Nothing, place) => run(cpu, around, place),
        (After::Rare, _) => rare::<KIND, 1>(cpu, around, place, op),
        (after, place) => End::new(place, after),
    }
}

/// One of the two instructions of `step`, when it is not one of the usual cases. That is in a
/// function of its own because calls need room for registers.
#[inline(never)]
fn rare<const KIND: u8, const PART: usize>(
    cpu: &mut Cpu,
    around: &mut Around<'_>,
    place: Place,
    op: Op,
) -> End {
    let Some(kind) = (const { parts(KIND)[PART] }) else {
        return End::new(place, After::NotPlain);
    };
    match one::<false>(kind, cpu, around, place, op) {
        (After::Nothing, place) => run(cpu, around, place),
        (after, place) => End::new(place, after),
    }
}

/// Runs an instruction of this kind. Gives the place of the next one.
#[inline(always)]
fn one<const QUICK: bool>(
    kind: u8,
    cpu: &mut Cpu,
    around: &mut Around<'_>,
    place: Place,
    op: Op,
) -> (After, Place) {
    let Around { memory, bus } = around;
    let (at, mut t) = (place.at(), cpu.t);
    let ends = bus.run_ends;
    let now = |memory: &Memory<'_>| ends - Op(memory.ops[(at + 1) & (OPS - 1)]).rest();
    let op = op.with_kind(kind);
    let after = plain::run::<QUICK>(op, at, cpu, &mut t, memory, bus, now);
    if matches!(after, After::NotPlain | After::Rare) {
        return (after, place);
    }
    cpu.t = t;
    bus.profile.count(kind);
    (after, place.next())
}

/// The jumps that `jump` knows.
const fn is_jump(kind: u8) -> bool {
    matches!(
        kind,
        k::Bt | k::Bf | k::BtS | k::BfS | k::Bra | k::Bsr | k::Jmp | k::Jsr | k::Rts
    )
}

/// Runs a jump. Leaves it to the main loop if an event is due, if it may end a loop that only
/// waits, and if there is something unusual in its slot or at its target. `SLOT` is
/// the kind of the instruction in the slot, or [`ANY`]: then those that are not among the most
/// frequent ones get a function of their own.
#[inline(always)]
fn jump<const SLOT: u8>(
    kind: u8,
    cpu: &mut Cpu,
    around: &mut Around<'_>,
    place: Place,
    op: Op,
) -> End {
    let Around { memory, bus } = around;
    let behind = place.at() + 1;
    let has_slot = !matches!(kind, k::Bt | k::Bf);
    let jumps = match kind {
        k::Bt | k::BtS => cpu.t != 0,
        k::Bf | k::BfS => cpu.t == 0,
        _ => true,
    };
    let is_near = !matches!(kind, k::Jmp | k::Jsr | k::Rts);
    let calls = matches!(kind, k::Bsr | k::Jsr);
    let distance = op.distance();
    let looks = is_near && jumps && !calls && distance < 0;
    let address = if kind == k::Rts {
        cpu.pr
    } else {
        cpu.r[op.n()]
    };
    if bus.run_ends >= bus.next_event
        || looks && bus.run_ends >= bus.watch.look_at
        || !is_near && (address & 1 != 0 || !is_code(address))
    {
        return End::new(place, After::NotPlain);
    }
    bus.profile.count(kind);
    if calls {
        // The upper byte is that of the program's place. The main loop would do the same again.
        cpu.pr = cpu.pc & 0xFF00_0000 | ((behind as u32 + 1) * 2) & (RAM as u32 - 1);
    }
    if has_slot {
        let slot = op.slot();
        let (n, m) = (slot.n(), slot.m());
        match if SLOT == ANY { slot.kind() } else { SLOT } {
            k::Nop => {}
            k::Mov => cpu.r[n] = cpu.r[m],
            k::MovImm => cpu.r[n] = slot.signed(),
            k::AddImm => cpu.r[n] = cpu.r[n].wrapping_add(slot.signed()),
            k::Add => cpu.r[n] = cpu.r[n].wrapping_add(cpu.r[m]),
            slot if SLOT == ANY => return SLOTS[usize::from(slot)](cpu, around, place, op),
            _ => {
                let (mut t, ends) = (cpu.t, bus.run_ends);
                let now = |_: &Memory<'_>| ends;
                let slot = slot.with_kind(SLOT);
                let after = plain::run::<true>(slot, behind, cpu, &mut t, memory, bus, now);
                if matches!(after, After::NotPlain | After::Rare) {
                    return End::new(place, After::NotPlain);
                }
                cpu.t = t;
            }
        }
    }
    let at = if !jumps {
        behind + usize::from(has_slot)
    } else if is_near {
        (behind + 1).wrapping_add_signed(distance as isize)
    } else {
        cpu.pc = address;
        address as usize % RAM / 2
    };
    let next = Place::new(at);
    bus.run_ends += Op(memory.ops[next.at()]).rest();
    if cfg!(debug_assertions) {
        // Without optimization, steps call each other, and that must end somewhere.
        End::new(next, After::Nothing)
    } else {
        run(cpu, around, next)
    }
}

/// No slot in particular.
const ANY: u8 = k::Undecoded;

/// Any jump with this instruction in its slot.
fn slot<const KIND: u8>(cpu: &mut Cpu, around: &mut Around<'_>, place: Place, op: Op) -> End {
    jump::<KIND>(op.kind(), cpu, around, place, op)
}

static STEPS: [Step; 256] = functions_by_number!(Step, step);
/// By the kind of the instruction in the slot.
static SLOTS: [Step; 256] = functions_by_number!(Step, slot);
