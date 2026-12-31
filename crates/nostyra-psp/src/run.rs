//! The main loop of the processor.

use crate::bus::Bus;
#[cfg(not(target_arch = "wasm32"))]
use crate::chain::{self, Around, Why};
use crate::code::{cost_of, PAGE};
use crate::cpu::{reg, Cpu};
use crate::decode::decode;
use crate::fpu::CONDITION;
use crate::memory::{in_ram, Memory, OPS, RAM_START};
use crate::op::{cost, is_late, kind as k, Op};
use crate::pairs::{pair, parts, with_pairs};
use crate::plain::{self, decide, After};

/// Why the processor stops.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exit {
    /// It is time for something else.
    Event,
    /// The program calls a function of the system.
    Call(u32),
    /// It went to a place without code, or found an instruction that does not exist there.
    Lost,
}

/// The address of an instruction.
#[inline(always)]
pub const fn address(at: usize) -> u32 {
    RAM_START + (at % OPS) as u32 * 4
}

/// What the instruction at `at` is, looked at alone.
fn single(memory: &Memory<'_>, at: usize) -> (u32, Op) {
    let opcode = memory.opcode(at);
    (opcode, decode(opcode, memory.has_prefix(at)))
}

/// Where a single instruction leads.
enum Way {
    Next(u32),
    Leave(u32, Exit),
}

/// Runs the instruction at `at`, together with the one behind it if it is a jump. For everything
/// that is too rare for the main loop.
#[inline(never)]
fn run_apart(at: usize, cpu: &mut Cpu, memory: &mut Memory<'_>, bus: &mut Bus) -> Way {
    let here = address(at);
    let (opcode, op) = single(memory, at);
    match op.kind() {
        k::Slot => {
            let (_, slot) = single(memory, (at + 1) % OPS);
            let (target, always) = decide(cpu, opcode, here);
            let next = target.unwrap_or(here.wrapping_add(8));
            if target.is_none() && !always {
                return Way::Next(next);
            }
            match slot.kind() {
                k::Syscall => return Way::Leave(next, Exit::Call(slot.value())),
                k::Slot | k::Illegal => return Way::Leave(here, Exit::Lost),
                _ => {
                    plain::run::<false>(slot, at + 2, cpu, memory, bus);
                }
            }
            Way::Next(next)
        }
        k::Syscall => Way::Leave(here + 4, Exit::Call(op.value())),
        k::Illegal => Way::Leave(here, Exit::Lost),
        _ => {
            plain::run::<false>(op, at + 1, cpu, memory, bus);
            Way::Next(here.wrapping_add(4))
        }
    }
}

/// Decodes the instruction in the slot of a jump. Whether [`run_slot`] knows it.
fn fits_slot(memory: &mut Memory<'_>, at: usize) -> bool {
    if memory.ops[at] == 0 {
        memory.decode_run(at);
    }
    let kind = parts(Op(memory.ops[at]).kind())[0];
    (k::Nop..=k::Cache).contains(&kind)
}

/// Runs a jump, and the instruction behind it that is at `at`. Gives the place where it goes.
#[inline(never)]
fn run_slot(op: Op, at: usize, cpu: &mut Cpu, memory: &mut Memory<'_>, bus: &mut Bus) -> u32 {
    let here = address(at.wrapping_sub(1));
    let (target, always) = decide(cpu, op.value(), here);
    if target.is_some() || always {
        let slot = Op(memory.ops[at & (OPS - 1)]);
        let slot = slot.with_kind(parts(slot.kind())[0]);
        plain::run::<false>(slot, at + 1, cpu, memory, bus);
    }
    target.unwrap_or(here.wrapping_add(8))
}

/// What the instruction at `at` costs when it runs alone.
fn cost_apart(memory: &Memory<'_>, at: usize) -> u64 {
    let (opcode, op) = single(memory, at);
    let mut costs = cost_of(opcode, op);
    if op.kind() == k::Slot {
        let (opcode, op) = single(memory, (at + 1) % OPS);
        costs += cost_of(opcode, op);
    }
    costs.into()
}

/// Where a late jump goes, if anywhere, for the one case in which its place has been thrown
/// away.
#[inline(never)]
fn finish(cpu: &mut Cpu, op: Op, at: usize) -> Option<u32> {
    let near = address(
        at.wrapping_sub(1)
            .wrapping_add_signed(op.number() as i32 as isize),
    );
    let (s, t) = (cpu.r[op.s()], cpu.r[op.t()]);
    let is_set = cpu.fcr31 & CONDITION != 0;
    let is_taken = match op.kind() {
        k::BeqLate => s == t,
        k::BneLate => s != t,
        k::BeqzLate => s == 0,
        k::BnezLate => s != 0,
        k::BlezLate => s as i32 <= 0,
        k::BgtzLate => s as i32 > 0,
        k::BltzLate => (s as i32) < 0,
        k::BgezLate => s as i32 >= 0,
        k::Bc1fLate => !is_set,
        k::Bc1tLate => is_set,
        kind => {
            if kind == k::JalLate {
                cpu.r[reg::RA] = address(at);
            } else if kind == k::JalrLate {
                cpu.r[op.d()] = address(at);
            }
            return Some(if matches!(kind, k::JLate | k::JalLate) {
                address(op.value() as usize)
            } else {
                s
            });
        }
    };
    is_taken.then_some(near)
}

/// Runs until `limit` on the clock, which counts half cycles, or until the program calls the
/// system.
// Some jumps do not need to know where they were.
#[allow(unused_assignments)]
pub fn run(
    cpu: &mut Cpu,
    mut memory: Memory<'_>,
    bus: &mut Bus,
    clock: &mut u64,
    limit: u64,
) -> Exit {
    let mut time = *clock;
    let Some(start) = in_ram(cpu.pc, 4).filter(|_| cpu.pc & 3 == 0) else {
        return Exit::Lost;
    };
    let mut at = start / 4;

    macro_rules! leave {
        ($next:expr, $exit:expr) => {{
            cpu.pc = $next;
            *clock = time;
            return $exit;
        }};
    }
    /// Goes on where a run begins.
    macro_rules! enter {
        ($at:expr) => {{
            at = $at & (OPS - 1);
            let op = Op(memory.ops[at]);
            if is_late(op.kind()) {
                // Only the instruction that was there before runs now.
                time += cost_apart(&memory, at);
                run_apart(at, cpu, &mut memory, bus);
                at = (at + 1) & (OPS - 1);
                if at % PAGE == 0 && time >= limit {
                    // As if it had been decoded for itself.
                    leave!(address(at), Exit::Event);
                }
                time += Op(memory.ops[at]).rest();
            } else {
                time += op.rest();
            }
        }};
    }
    macro_rules! jump_near {
        ($at:expr) => {{
            let next = $at & (OPS - 1);
            if time >= limit {
                leave!(address(next), Exit::Event);
            }
            enter!(next);
        }};
    }
    macro_rules! jump {
        ($address:expr) => {{
            let address: u32 = $address;
            match in_ram(address, 4) {
                Some(place) if time < limit && address & 3 == 0 => enter!(place / 4),
                _ => leave!(address, Exit::Event),
            }
        }};
    }
    /// What follows a plain instruction. Goes on behind this if it was none.
    macro_rules! after {
        ($after:expr) => {
            match $after {
                After::Nothing => continue,
                After::NewCode(next) => {
                    time -= next.rest();
                    if is_late(next.kind()) {
                        time += u64::from(cost(next.kind()));
                        match finish(cpu, next, (at + 1) & (OPS - 1)) {
                            Some(target) => jump!(target),
                            None => enter!(at + 1),
                        }
                    } else {
                        enter!(at);
                    }
                    continue;
                }
                After::NotPlain | After::Rare => {}
            }
        };
    }
    /// A branch in its own place: `at` is the place behind it.
    macro_rules! early {
        ($op:expr, $jumps:expr) => {
            if $jumps {
                jump_near!(at.wrapping_add_signed($op.number() as i32 as isize));
            } else {
                enter!(at + 1);
            }
        };
    }
    /// A branch in the place of the instruction that was behind it.
    macro_rules! late {
        ($op:expr, $jumps:expr) => {
            if $jumps {
                jump_near!((at - 1).wrapping_add_signed($op.number() as i32 as isize));
            } else {
                enter!(at);
            }
        };
    }
    macro_rules! branch {
        (Beq, $op:expr) => {
            early!($op, cpu.r[$op.s()] == cpu.r[$op.t()])
        };
        (Bne, $op:expr) => {
            early!($op, cpu.r[$op.s()] != cpu.r[$op.t()])
        };
        (Beqz, $op:expr) => {
            early!($op, cpu.r[$op.s()] == 0)
        };
        (Bnez, $op:expr) => {
            early!($op, cpu.r[$op.s()] != 0)
        };
        (Blez, $op:expr) => {
            early!($op, cpu.r[$op.s()] as i32 <= 0)
        };
        (Bgtz, $op:expr) => {
            early!($op, cpu.r[$op.s()] as i32 > 0)
        };
        (Bltz, $op:expr) => {
            early!($op, (cpu.r[$op.s()] as i32) < 0)
        };
        (Bgez, $op:expr) => {
            early!($op, cpu.r[$op.s()] as i32 >= 0)
        };
        (Bc1f, $op:expr) => {
            early!($op, cpu.fcr31 & CONDITION == 0)
        };
        (Bc1t, $op:expr) => {
            early!($op, cpu.fcr31 & CONDITION != 0)
        };
        (BeqLate, $op:expr) => {
            late!($op, cpu.r[$op.s()] == cpu.r[$op.t()])
        };
        (BneLate, $op:expr) => {
            late!($op, cpu.r[$op.s()] != cpu.r[$op.t()])
        };
        (BeqzLate, $op:expr) => {
            late!($op, cpu.r[$op.s()] == 0)
        };
        (BnezLate, $op:expr) => {
            late!($op, cpu.r[$op.s()] != 0)
        };
        (BlezLate, $op:expr) => {
            late!($op, cpu.r[$op.s()] as i32 <= 0)
        };
        (BgtzLate, $op:expr) => {
            late!($op, cpu.r[$op.s()] as i32 > 0)
        };
        (BltzLate, $op:expr) => {
            late!($op, (cpu.r[$op.s()] as i32) < 0)
        };
        (BgezLate, $op:expr) => {
            late!($op, cpu.r[$op.s()] as i32 >= 0)
        };
        (Bc1fLate, $op:expr) => {
            late!($op, cpu.fcr31 & CONDITION == 0)
        };
        (Bc1tLate, $op:expr) => {
            late!($op, cpu.fcr31 & CONDITION != 0)
        };
        (J, $op:expr) => {
            jump_near!($op.value() as usize)
        };
        (JLate, $op:expr) => {
            jump_near!($op.value() as usize)
        };
        (Jal, $op:expr) => {{
            cpu.r[reg::RA] = address(at + 1);
            jump_near!($op.value() as usize);
        }};
        (JalLate, $op:expr) => {{
            cpu.r[reg::RA] = address(at);
            jump_near!($op.value() as usize);
        }};
        (Jr, $op:expr) => {
            jump!(cpu.r[$op.s()])
        };
        (JrLate, $op:expr) => {
            jump!(cpu.r[$op.s()])
        };
        (Jalr, $op:expr) => {{
            let target = cpu.r[$op.s()];
            cpu.r[$op.d()] = address(at + 1);
            jump!(target);
        }};
        (JalrLate, $op:expr) => {{
            let target = cpu.r[$op.s()];
            cpu.r[$op.d()] = address(at);
            jump!(target);
        }};
    }
    /// Runs the instruction before `at`, whose kind is known.
    macro_rules! known {
        ($kind:ident, $op:expr) => {{
            let op = $op.with_kind(k::$kind);
            bus.profile.count(k::$kind);
            plain::run::<false>(op, at, cpu, &mut memory, bus)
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
    macro_rules! run_rest {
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
                _ => leave!(address(at - 1), Exit::Lost),
            }
        };
    }

    enter!(at);
    loop {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut around = Around {
                memory: memory.again(),
                bus,
                time,
                limit,
                target: 0,
            };
            let mut end = chain::run(cpu, &mut around, at);
            while end.why() == Why::Step {
                end = chain::run(cpu, &mut around, end.at());
            }
            time = around.time;
            let target = around.target;
            at = end.at();
            match end.why() {
                Why::NotHere | Why::Step => {}
                Why::Jumped => {
                    enter!(at);
                    continue;
                }
                Why::Far => jump!(target),
            }
        }
        let op = Op(memory.ops[at & (OPS - 1)]);
        bus.profile.count(op.kind());
        at += 1;
        // Most instructions are plain. They come first, so that they need only one jump to
        // the code for their kind.
        after!(plain::run::<false>(op, at, cpu, &mut memory, bus));
        match op.kind() {
            k::Undecoded => {
                at -= 1;
                memory.decode_run(at & (OPS - 1));
                enter!(at);
            }
            k::Beq => branch!(Beq, op),
            k::Bne => branch!(Bne, op),
            k::Beqz => branch!(Beqz, op),
            k::Bnez => branch!(Bnez, op),
            k::Blez => branch!(Blez, op),
            k::Bgtz => branch!(Bgtz, op),
            k::Bltz => branch!(Bltz, op),
            k::Bgez => branch!(Bgez, op),
            k::Bc1f => branch!(Bc1f, op),
            k::Bc1t => branch!(Bc1t, op),
            k::BeqLate => branch!(BeqLate, op),
            k::BneLate => branch!(BneLate, op),
            k::BeqzLate => branch!(BeqzLate, op),
            k::BnezLate => branch!(BnezLate, op),
            k::BlezLate => branch!(BlezLate, op),
            k::BgtzLate => branch!(BgtzLate, op),
            k::BltzLate => branch!(BltzLate, op),
            k::BgezLate => branch!(BgezLate, op),
            k::Bc1fLate => branch!(Bc1fLate, op),
            k::Bc1tLate => branch!(Bc1tLate, op),
            k::J => branch!(J, op),
            k::Jal => branch!(Jal, op),
            k::Jr => branch!(Jr, op),
            k::Jalr => branch!(Jalr, op),
            k::JLate => branch!(JLate, op),
            k::JalLate => branch!(JalLate, op),
            k::JrLate => branch!(JrLate, op),
            k::JalrLate => branch!(JalrLate, op),
            k::Call => {
                let back = cpu.r[reg::RA];
                leave!(back, Exit::Call(op.value()));
            }
            k::Syscall => leave!(address(at), Exit::Call(op.value())),
            k::Illegal => leave!(address(at - 1), Exit::Lost),
            k::Slot if fits_slot(&mut memory, at & (OPS - 1)) => {
                jump!(run_slot(op, at, cpu, &mut memory, bus));
            }
            k::Slot | k::PageEnd => {
                if op.kind() == k::PageEnd {
                    time += cost_apart(&memory, at - 1);
                }
                match run_apart(at - 1, cpu, &mut memory, bus) {
                    Way::Next(next) => jump!(next),
                    Way::Leave(next, exit) => leave!(next, exit),
                }
            }
            _ => with_pairs!(run_rest op),
        }
    }
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
