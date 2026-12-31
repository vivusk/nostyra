//! The function of Rust that translated code calls.
#![allow(unsafe_code)]

use super::translate::{GO_ON, LOOK};
use crate::code::PAGE;
use crate::console::Console;
use crate::cpu::exception;
use crate::memory::{OPS, RAM};
use crate::op::{kind as k, Op};
use crate::plain::{self, After};

/// Runs one instruction of a block as the interpreter does it: see `translate::order`. Gives 0
/// if the block goes on behind it, or else why translated code has to come back.
fn execute(console: &mut Console, pc: u32, order: u64) -> u32 {
    let op = Op(order & 0x0FFF_FFFF);
    let spent = (order >> 32) as u32 & 0xFFFF;
    let in_slot = order >> 63 != 0;
    let Console {
        cpu,
        memory,
        bus,
        jit,
        ..
    } = console;
    let mut memory = memory.parts();
    jit.times.executed += 1;
    let now = jit.times.now(cpu.slice) + u64::from(spent);
    let mut t = cpu.t;
    let after = if op.kind() == k::Divide {
        let (low, count) = (op.number() as usize & 15, op.number() >> 4);
        t = cpu.divide(op.n(), op.m(), low, count, t);
        After::Nothing
    } else {
        let at = pc as usize / 2 % OPS;
        plain::run::<false>(op, at, cpu, &mut t, &mut memory, bus, |_| now)
    };
    cpu.t = t;
    if after == After::NotPlain {
        cpu.fault = exception::ILLEGAL;
    }
    if cpu.fault != 0 {
        let code = match std::mem::take(&mut cpu.fault) {
            exception::ILLEGAL if in_slot => exception::ILLEGAL_SLOT,
            code => code,
        };
        // Exceptions come back to the instruction, or to the jump before it.
        cpu.raise(code, pc);
        bus.report_fault(code, pc);
        cpu.slice = jit.times.stop(now, 0);
        return LOOK;
    }
    let next = pc & 0xFF00_0000 | pc.wrapping_add(2) & (RAM as u32 - 1);
    if memory.covered.is_suspect() {
        // The rest of this block may be another one now.
        cpu.slice = jit.times.stop(now, if in_slot { spent } else { 0 });
        if in_slot {
            return 0;
        }
        cpu.pc = next;
        // Events are looked at behind the last instruction of a page, too.
        let looks = after == After::Look || (next as usize / 2).is_multiple_of(PAGE);
        return if looks { LOOK } else { GO_ON };
    }
    if after == After::Look && !in_slot && now >= bus.next_event {
        cpu.slice = jit.times.stop(now, 0);
        cpu.pc = next;
        return LOOK;
    }
    if after != After::Nothing || bus.next_event < jit.times.ends {
        cpu.slice = jit.times.begin(bus, now, spent);
    }
    0
}

/// One convention for x86-64 on every system. The compiler does what Windows wants
/// otherwise, on both sides of a call.
macro_rules! crossing {
    ($abi:literal) => {
        type Call = unsafe extern $abi fn(*mut Console, u32, u64) -> u64;

        unsafe extern $abi fn execute_order(console: *mut Console, pc: u32, order: u64) -> u64 {
            // SAFETY: see `enter`: the pointer is the one it got, and nothing else uses the
            // console while translated code runs.
            u64::from(execute(unsafe { &mut *console }, pc, order))
        }
    };
}
#[cfg(target_arch = "x86_64")]
crossing!("sysv64");
#[cfg(not(target_arch = "x86_64"))]
crossing!("C");

/// The address of `execute`, or its number in WebAssembly.
pub fn address() -> u64 {
    execute_order as Call as usize as u64
}
