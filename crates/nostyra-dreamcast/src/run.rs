//! The main loop of the processor.

use crate::bus::Bus;
use crate::code::PAGE;
use crate::cpu::{exception, sr, Cpu};
use crate::decode::decode;
use crate::memory::{Memory, OPS, RAM};
use crate::op::{kind as k, Op};
use crate::pairs::{pair, with_pairs};
use crate::plain::{self, After};
use crate::wait;
use crate::walk::Start;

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

/// Whether a program can run there.
pub fn is_code(address: u32) -> bool {
    address >> 29 != 7 && address >> 26 & 7 == 3
}

/// Runs until `bus.next_event`, or until the processor sleeps. `clock` is the time.
pub fn run(cpu: &mut Cpu, mut memory: Memory<'_>, bus: &mut Bus, clock: &mut u64) {
    if cpu.pc & 1 != 0 || !is_code(cpu.pc) {
        bus.lose_program(cpu.pc);
        *clock = (*clock).max(bus.next_event);
        return;
    }
    let mut time = *clock;
    let mut t = cpu.t;
    let mut at = place(cpu.pc);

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
                k::Add => cpu.r[slot.n()] = cpu.r[slot.n()].wrapping_add(cpu.r[slot.m()]),
                k::Fldi0 => cpu.f[slot.n()] = 0,
                k::Fldi1 => cpu.f[slot.n()] = 0x3F80_0000,
                k::Fsts => cpu.f[slot.n()] = cpu.fpul,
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
    /// A jump to a place nearby, maybe at the end of a loop that only waits.
    macro_rules! jump_back {
        ($op:expr) => {{
            let distance = $op.distance();
            let target = (at + 1).wrapping_add_signed(distance as isize);
            if distance < 0 && time >= bus.watch.look_at && time < bus.next_event {
                let from = at;
                let start = Start { from, target, time };
                time = wait::look(cpu, t, memory.again(), bus, start);
            }
            jump_near!(target);
        }};
    }

    /// What follows a plain instruction. Goes on behind this if it was none.
    macro_rules! after {
        ($after:expr) => {
            match $after {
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
        };
    }
    macro_rules! branch {
        (Bt, $op:expr) => {
            if t != 0 {
                jump_back!($op);
            } else {
                enter!(at);
            }
        };
        (Bf, $op:expr) => {
            if t == 0 {
                jump_back!($op);
            } else {
                enter!(at);
            }
        };
        (BtS, $op:expr) => {
            branch!($op, t != 0)
        };
        (BfS, $op:expr) => {
            branch!($op, t == 0)
        };
        (Bra, $op:expr) => {{
            slot!($op);
            jump_back!($op);
        }};
        ($op:expr, $jumps:expr) => {{
            let jumps = $jumps;
            slot!($op);
            if jumps {
                jump_back!($op);
            } else {
                // The slot may have touched something.
                jump_near!(at + 1);
            }
        }};
    }
    /// Runs the instruction before `at`, whose kind is known.
    macro_rules! known {
        ($kind:ident, $op:expr) => {{
            let op = $op.with_kind(k::$kind);
            bus.profile.count(k::$kind);
            let now = |memory: &Memory<'_>| time - Op(memory.ops[at & (OPS - 1)]).rest();
            plain::run(op, at - 1, cpu, &mut t, &mut memory, bus, now)
        }};
    }
    /// The second one of a pair.
    macro_rules! second {
        () => {{
            let op = Op(memory.ops[at & (OPS - 1)]);
            at += 1;
            op
        }};
    }
    macro_rules! run_pair {
        (plain { $($name:ident $first:ident $second:ident,)* }
         jumps { $($jump:ident $before:ident $how:ident,)* } $op:expr) => {
            match $op.kind() {
                $(pair::$name => {
                    let mut after = known!($first, $op);
                    if after == After::Nothing {
                        after = known!($second, second!());
                    }
                    after!(after);
                })*
                $(pair::$jump => {
                    let after = known!($before, $op);
                    if after != After::Nothing {
                        after!(after);
                    }
                    let op = second!();
                    bus.profile.count(k::$how);
                    branch!($how, op);
                })*
                _ => {
                    cpu.fault = exception::ILLEGAL;
                    fault!(false);
                }
            }
        };
    }

    enter!(at);
    loop {
        let op = Op(memory.ops[at & (OPS - 1)]);
        bus.profile.count(op.kind());
        at += 1;
        // Most instructions are plain. They come first, so that they need only one jump to
        // the code for their kind.
        let now = |memory: &Memory<'_>| time - Op(memory.ops[at & (OPS - 1)]).rest();
        after!(plain::run(op, at - 1, cpu, &mut t, &mut memory, bus, now));
        match op.kind() {
            k::Undecoded => {
                at -= 1;
                memory.decode_run(at & (OPS - 1));
                enter!(at);
            }
            k::Bt => branch!(Bt, op),
            k::Bf => branch!(Bf, op),
            k::BtS => branch!(BtS, op),
            k::BfS => branch!(BfS, op),
            k::Bra => branch!(Bra, op),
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
                            jump_back!(op);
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
            _ => with_pairs!(run_pair op),
        }
    }
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
