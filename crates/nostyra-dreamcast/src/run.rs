//! The main loop of the processor.

use crate::bus::Bus;
use crate::code::PAGE;
use crate::cpu::{exception, sr, Cpu};
use crate::decode::decode;
use crate::memory::{Memory, OPS, RAM};
use crate::op::{kind as k, Op};
use crate::plain::{self, After};

/// The instruction in a slot, or one that is not decoded for good. Rare enough for a function of
/// its own. T goes in and out by value: the main loop keeps it in a register.
#[inline(never)]
fn run_apart(
    op: Op,
    at: usize,
    cpu: &mut Cpu,
    mut t: u32,
    mut memory: Memory<'_>,
    bus: &mut Bus,
    clock: u64,
) -> (After, u32) {
    let after = plain::run(op, at, cpu, &mut t, &mut memory, bus, |_| clock);
    if after == After::NotPlain {
        // No slot may hold such an instruction.
        cpu.fault = exception::ILLEGAL;
        return (After::Look, t);
    }
    (after, t)
}

/// The number of an instruction in main memory.
#[inline(always)]
fn place(address: u32) -> usize {
    address as usize % RAM / 2
}

/// Registers when a loop that may only wait was last at its end.
pub struct Waiting {
    at: usize,
    time: u64,
    r: [u32; 16],
    t: u32,
}

impl Waiting {
    pub fn new() -> Self {
        Self {
            at: usize::MAX,
            time: 0,
            r: [0; 16],
            t: 0,
        }
    }

    pub fn forget(&mut self) {
        self.at = usize::MAX;
    }
}

/// Runs until `bus.next_event`, or until the processor sleeps. `clock` is the time.
pub fn run(cpu: &mut Cpu, mut memory: Memory<'_>, bus: &mut Bus, clock: &mut u64) {
    let is_code = |address: u32| address >> 29 != 7 && address >> 26 & 7 == 3;
    if cpu.pc & 1 != 0 || !is_code(cpu.pc) {
        bus.lose_program(cpu.pc);
        *clock = (*clock).max(bus.next_event);
        return;
    }
    let mut time = *clock;
    let mut t = cpu.t;
    let mut at = place(cpu.pc);
    bus.waiting.forget();

    macro_rules! rest {
        () => {
            Op(memory.ops[at]).rest()
        };
    }
    macro_rules! leave {
        ($next:expr) => {{
            cpu.pc = $next;
            cpu.t = t;
            *clock = time;
            return;
        }};
    }
    /// The address of an instruction near here.
    macro_rules! address {
        ($at:expr) => {
            cpu.pc & 0xFF00_0000 | ($at as u32 * 2) & (RAM as u32 - 1)
        };
    }
    /// Goes on somewhere on the same 16 MiB, where a run begins.
    macro_rules! enter {
        ($at:expr) => {{
            at = $at & (OPS - 1);
            time += rest!();
        }};
    }
    macro_rules! jump_near {
        ($at:expr) => {{
            at = $at & (OPS - 1);
            if time >= bus.next_event {
                leave!(address!(at));
            }
            time += rest!();
        }};
    }
    macro_rules! jump {
        ($address:expr) => {{
            let address: u32 = $address;
            if time >= bus.next_event || address & 1 != 0 || !is_code(address) {
                leave!(address);
            }
            // Only the upper byte counts from here on.
            cpu.pc = address;
            at = place(address);
            time += rest!();
        }};
    }
    /// An exception in the instruction before `at`, or in that jump's slot.
    macro_rules! fault {
        ($in_slot:expr) => {{
            let code = std::mem::take(&mut cpu.fault);
            let code = match code {
                exception::ILLEGAL if $in_slot => exception::ILLEGAL_SLOT,
                code => code,
            };
            cpu.t = t;
            let back = address!(at.wrapping_sub(1));
            cpu.raise(code, back);
            bus.report_fault(code, back);
            leave!(cpu.pc);
        }};
    }
    /// Runs the slot of a jump. Does not come back if that fails.
    macro_rules! slot {
        ($op:expr) => {{
            let slot = $op.slot();
            match slot.kind() {
                // The usual ones.
                k::Nop => {}
                k::Mov => cpu.r[slot.n()] = cpu.r[slot.m()],
                k::MovImm => cpu.r[slot.n()] = slot.signed(),
                k::AddImm => cpu.r[slot.n()] = cpu.r[slot.n()].wrapping_add(slot.signed()),
                _ => {
                    let after;
                    (after, t) = run_apart(slot, at, cpu, t, memory.again(), bus, time);
                    if after == After::Look && cpu.fault != 0 {
                        fault!(true);
                    }
                }
            }
        }};
    }
    /// A jump to a place nearby, at the end of a loop that might only wait.
    macro_rules! jump_back {
        ($op:expr, $slots:expr) => {{
            let distance = $op.distance();
            let from = at;
            let target = (at + 1).wrapping_add_signed(distance as isize);
            if (-LONGEST_WAIT..0).contains(&distance) && time < bus.next_event {
                let period = Op(memory.ops[target & (OPS - 1)]).rest();
                if period != 0
                    && is_waiting(cpu, t, &memory, bus, (target, from, $slots), (time, period))
                {
                    // As many rounds as fit, and the one in which the event is noticed.
                    let rounds = (bus.next_event - time).div_ceil(period);
                    bus.count_waiting(rounds * period);
                    time += rounds * period;
                }
            }
            jump_near!(target);
        }};
    }

    enter!(at);
    loop {
        let op = Op(memory.ops[at & (OPS - 1)]);
        bus.profile.count(op.kind());
        at += 1;
        // Most instructions are plain. They come first, so that they need only one jump to
        // the code for their kind.
        let now = |memory: &Memory<'_>| time - Op(memory.ops[at & (OPS - 1)]).rest();
        match plain::run(op, at - 1, cpu, &mut t, &mut memory, bus, now) {
            After::Nothing => continue,
            After::NewCode => {
                time = bus.now;
                enter!(at);
                continue;
            }
            After::Look => {
                time = bus.now;
                if cpu.fault != 0 {
                    fault!(false);
                }
                jump_near!(at);
                continue;
            }
            After::NotPlain => {}
        }
        match op.kind() {
            k::Undecoded => {
                at -= 1;
                memory.decode_run(at & (OPS - 1));
                enter!(at);
            }
            k::Bt => {
                if t != 0 {
                    jump_back!(op, 0);
                } else {
                    enter!(at);
                }
            }
            k::Bf => {
                if t == 0 {
                    jump_back!(op, 0);
                } else {
                    enter!(at);
                }
            }
            k::BtS | k::BfS => {
                let jumps = (t != 0) == (op.kind() == k::BtS);
                slot!(op);
                if jumps {
                    jump_back!(op, 1);
                } else {
                    // The slot may have touched something.
                    jump_near!(at + 1);
                }
            }
            k::Bra => {
                slot!(op);
                jump_back!(op, 1);
            }
            k::Bsr => {
                cpu.pr = address!(at + 1);
                slot!(op);
                jump_near!((at + 1).wrapping_add_signed(op.distance() as isize));
            }
            k::Braf => {
                let target = address!(at + 1).wrapping_add(cpu.r[op.n()]);
                slot!(op);
                jump!(target);
            }
            k::Bsrf => {
                let back = address!(at + 1);
                let target = back.wrapping_add(cpu.r[op.n()]);
                cpu.pr = back;
                slot!(op);
                jump!(target);
            }
            k::Jmp => {
                let target = cpu.r[op.n()];
                slot!(op);
                jump!(target);
            }
            k::Jsr => {
                let target = cpu.r[op.n()];
                cpu.pr = address!(at + 1);
                slot!(op);
                jump!(target);
            }
            k::Rts => {
                let target = cpu.pr;
                slot!(op);
                jump!(target);
            }
            k::Rte => {
                let target = cpu.spc;
                cpu.set_status(cpu.ssr);
                t = cpu.t;
                slot!(op);
                // Interrupts may be allowed again.
                bus.look_now();
                leave!(target);
            }
            k::Trapa => {
                cpu.tra = op.number() << 2;
                cpu.t = t;
                cpu.raise(exception::TRAP, address!(at));
                leave!(cpu.pc);
            }
            k::Sleep => {
                cpu.sleeps = true;
                leave!(address!(at));
            }
            k::LdcSr | k::LdcIncSr => {
                let n = op.n();
                let mut value = cpu.r[n];
                if op.kind() == k::LdcIncSr {
                    let load = Op::new(k::LoadL, 0, n as u32, 0);
                    // Loads into R0 and puts that back.
                    let (kept, address) = (cpu.r[0], cpu.r[n]);
                    (_, t) = run_apart(load, at, cpu, t, memory.again(), bus, time);
                    value = cpu.r[0];
                    cpu.r[0] = kept;
                    cpu.r[n] = address.wrapping_add(4);
                    if cpu.fault != 0 {
                        fault!(false);
                    }
                }
                cpu.set_status(value);
                t = cpu.t;
                if cpu.sr & sr::BLOCK == 0 {
                    bus.look_now();
                }
                jump_near!(at);
            }
            k::Service => {
                cpu.t = t;
                cpu.pc = address!(at - 1);
                *clock = time;
                bus.now = time;
                crate::bios::serve(cpu, memory.again(), bus);
                t = cpu.t;
                time = time.max(bus.now);
                let back = cpu.pc;
                jump!(back);
            }
            k::Divide => {
                let (low, count) = (op.number() & 15, op.number() >> 4);
                t = cpu.divide(op.n(), op.m(), low as usize, count, t);
                at += 2 * count as usize - 1;
                for _ in 0..count {
                    bus.profile.count(k::Rotcl);
                    bus.profile.count(k::Div1);
                }
            }
            k::PageEnd => {
                debug_assert!(at.is_multiple_of(PAGE));
                let op = decode(memory.opcode(at - 1), 0);
                match op.kind() {
                    k::Bt | k::Bf => {
                        if (t != 0) == (op.kind() == k::Bt) {
                            jump_back!(op, 0);
                        } else {
                            jump_near!(at);
                        }
                    }
                    _ => {
                        (_, t) = run_apart(op, at - 1, cpu, t, memory.again(), bus, time);
                        if cpu.fault != 0 {
                            fault!(false);
                        }
                        jump_near!(at);
                    }
                }
            }
            _ => {
                cpu.fault = exception::ILLEGAL;
                fault!(false);
            }
        }
    }
}

/// The longest loop that is looked at, in instructions.
const LONGEST_WAIT: i32 = 12;

/// Whether a loop from `start` to the jump before `end` does nothing but wait: it stores
/// nothing, reads nothing that changes by itself, and has come round without changing a register.
/// Then it goes on like that until an event.
#[inline(never)]
fn is_waiting(
    cpu: &Cpu,
    t: u32,
    memory: &Memory<'_>,
    bus: &mut Bus,
    (start, end, slots): (usize, usize, usize),
    (time, period): (u64, u64),
) -> bool {
    // Any other way round takes longer than the loop itself.
    let is_next_round = bus.waiting.at == end && bus.waiting.time + period == time;
    let is_same = is_next_round && bus.waiting.t == t && bus.waiting.r == cpu.r;
    if is_same && !std::mem::take(&mut bus.has_read_changing) {
        return (start..end - 1).all(|at| only_looks(Op(memory.ops[at & (OPS - 1)]).kind()))
            && (slots == 0 || only_looks(Op(memory.ops[(end - 1) & (OPS - 1)]).slot().kind()));
    }
    bus.has_read_changing = false;
    bus.waiting = Waiting {
        at: end,
        time,
        r: cpu.r,
        t,
    };
    false
}

/// Whether an instruction changes nothing but R0 to R15 and T.
fn only_looks(kind: u8) -> bool {
    (k::Nop..=k::LoadL).contains(&kind)
        || (k::LoadAtB..=k::LoadGbrL).contains(&kind)
        || (k::Add..=k::CmpStr).contains(&kind)
        || (k::ExtsB..=k::TstImm).contains(&kind)
        || (k::Rotl..=k::Shlr16).contains(&kind)
        || matches!(kind, k::TstB | k::Dt | k::ClrT | k::SetT | k::Stc)
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
