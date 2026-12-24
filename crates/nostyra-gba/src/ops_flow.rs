//! Branches, exceptions and the status registers.

use crate::code::{Handler, Op};
use crate::console::Console;
use crate::cpu::{Time, SUPERVISOR, THUMB, UNDEFINED, USER};

/// To the address in `imm`. `WAITS` marks the end of a loop that may only wait.
pub fn branch<const WAITS: bool>(m: &mut Console, op: Op, time: Time) -> Time {
    if WAITS {
        m.go_round(op.imm(), time)
    } else {
        m.jump(op.imm(), time)
    }
}

fn conditional<const CONDITION: u8, const WAITS: bool>(
    m: &mut Console,
    op: Op,
    time: Time,
) -> Time {
    if m.cpu.passes(CONDITION) {
        branch::<WAITS>(m, op, time)
    } else {
        time
    }
}

pub fn branch_if(condition: u8, waits: bool) -> Handler {
    macro_rules! table {
        ($($condition:literal)*) => {
            match (condition, waits) {
                $(($condition, false) => conditional::<$condition, false>,
                ($condition, true) => conditional::<$condition, true>,)*
                (_, false) => branch::<false>,
                (_, true) => branch::<true>,
            }
        };
    }
    table!(0 1 2 3 4 5 6 7 8 9 10 11 12 13)
}

/// The address after the instruction, as calls keep it.
#[inline(always)]
fn return_address(m: &Console) -> u32 {
    m.pc() | u32::from(m.cpu.thumb)
}

/// Thumb's BL, both halves.
pub fn call(m: &mut Console, op: Op, mut time: Time) -> Time {
    m.cpu.r[14] = m.pc().wrapping_add(2) | 1;
    // The fetch of the second half.
    time.clock = (time.clock + m.fetch.base).max(time.ready);
    time.ready += m.fetch.step;
    m.jump(op.imm(), time)
}

pub fn call_second_half(m: &mut Console, op: Op, time: Time) -> Time {
    let target = m.cpu.r[14].wrapping_add(op.imm());
    m.cpu.r[14] = return_address(m);
    m.jump(target, time)
}

pub fn branch_with_link(m: &mut Console, op: Op, time: Time) -> Time {
    m.cpu.r[14] = return_address(m);
    m.jump(op.imm(), time)
}

pub fn branch_exchange(m: &mut Console, op: Op, time: Time) -> Time {
    m.jump_exchange(m.cpu.reg(op.c()), time)
}

pub fn software_interrupt(m: &mut Console, _: Op, time: Time) -> Time {
    let from = m.pc();
    m.cpu.except(SUPERVISOR, from);
    m.set_thumb(false);
    m.jump(8, time)
}

pub fn undefined(m: &mut Console, _: Op, time: Time) -> Time {
    let from = m.pc();
    m.cpu.except(UNDEFINED, from);
    m.set_thumb(false);
    m.jump(4, time)
}

/// `imm` is 1 for the saved status.
pub fn read_status(m: &mut Console, op: Op, time: Time) -> Time {
    let value = if op.imm() != 0 {
        m.cpu.spsr()
    } else {
        m.cpu.cpsr()
    };
    m.cpu.set_reg(op.a(), value);
    time
}

/// `a` selects the bytes to write, bit 7 of it the saved status. The value is `imm`, or
/// register `c` if `b` is set.
pub fn write_status(m: &mut Console, op: Op, time: Time) -> Time {
    let value = if op.b() != 0 {
        m.cpu.reg(op.c())
    } else {
        op.imm()
    };
    let mut mask = (0..4).fold(0, |mask, i| {
        mask | ((u32::from(op.a()) >> i & 1) * 0xFF) << (8 * i)
    });
    if op.a() & 0x80 != 0 {
        if m.cpu.has_spsr() {
            let value = m.cpu.spsr() & !mask | value & mask;
            m.cpu.set_spsr(value);
        }
        return time;
    }
    if m.cpu.mode == USER {
        mask &= 0xFF00_0000;
    }
    let value = m.cpu.cpsr() & !mask | value & mask & !THUMB;
    m.cpu.set_cpsr(value);
    // An interrupt may have been waiting for this.
    m.attention();
    time
}

/// Leaves an exception: the saved status comes back along with the jump.
pub fn restore_and_jump(m: &mut Console, address: u32, time: Time) -> Time {
    let status = m.cpu.spsr();
    m.cpu.set_cpsr(status);
    m.set_thumb(status & THUMB != 0);
    m.attention();
    m.jump(address, time)
}
