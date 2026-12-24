//! ARM loads and stores with all their ways to form an address.

use crate::code::{Handler, Op};
use crate::console::Console;
use crate::cpu::{Time, FIQ};
use crate::ops_arm::{operand, LEFT, NUMBER, REGISTER, RIGHT, ROTATE, ROTATE_CARRY, SIGNED_RIGHT};
use crate::ops_flow::restore_and_jump;
use crate::ops_memory::*;

/// How the base register changes.
const KEEP: u8 = 0;
/// The access is at the new address, which goes to the base.
const BEFORE: u8 = 1;
/// The access is at the old address.
const AFTER: u8 = 2;

/// The offset is `imm` (negative numbers as they are), or register `c` shifted by `imm`,
/// subtracted if bit 8 of `imm` is set.
#[inline(always)]
fn addresses<const FORM: u8, const BASE: u8>(m: &Console, op: Op) -> (u32, u32) {
    let base = m.cpu.reg(op.b());
    let offset = if FORM == NUMBER {
        op.imm()
    } else {
        let (offset, _) = operand::<FORM>(m, op);
        if op.imm() & 0x100 != 0 {
            offset.wrapping_neg()
        } else {
            offset
        }
    };
    let moved = base.wrapping_add(offset);
    (if BASE == AFTER { base } else { moved }, moved)
}

fn load_arm<const SIZE: u8, const FORM: u8, const BASE: u8>(
    m: &mut Console,
    op: Op,
    time: Time,
) -> Time {
    let (address, moved) = addresses::<FORM, BASE>(m, op);
    // What is loaded wins if both go to the same register.
    if BASE != KEEP {
        m.cpu.set_reg(op.b(), moved);
    }
    if op.a() == 15 {
        let time = load_to::<SIZE>(m, 15, address, time);
        return m.jump(m.cpu.r[15], time);
    }
    load_to::<SIZE>(m, op.a(), address, time)
}

fn store_arm<const SIZE: u8, const FORM: u8, const BASE: u8>(
    m: &mut Console,
    op: Op,
    time: Time,
) -> Time {
    let (address, moved) = addresses::<FORM, BASE>(m, op);
    // R15 is one opcode further on by the time it is stored.
    let ahead = if op.a() == 15 { 4 } else { 0 };
    let value = m.cpu.reg(op.a()).wrapping_add(ahead);
    if BASE != KEEP {
        m.cpu.set_reg(op.b(), moved);
    }
    store_to::<SIZE>(m, address, value, time)
}

/// `base`: 0 keeps the base, 1 changes it before the access, 2 after it.
pub fn transfer(loads: bool, size: u8, form: u8, base: u8) -> Handler {
    macro_rules! by_base {
        ($run:ident, $size:ident, $form:ident) => {
            match base {
                KEEP => $run::<$size, $form, KEEP>,
                BEFORE => $run::<$size, $form, BEFORE>,
                _ => $run::<$size, $form, AFTER>,
            }
        };
    }
    macro_rules! by_form {
        ($run:ident, $size:ident) => {
            match form {
                NUMBER => by_base!($run, $size, NUMBER),
                REGISTER => by_base!($run, $size, REGISTER),
                LEFT => by_base!($run, $size, LEFT),
                RIGHT => by_base!($run, $size, RIGHT),
                SIGNED_RIGHT => by_base!($run, $size, SIGNED_RIGHT),
                ROTATE => by_base!($run, $size, ROTATE),
                _ => by_base!($run, $size, ROTATE_CARRY),
            }
        };
    }
    // Halfwords have no shifted offsets.
    macro_rules! by_short_form {
        ($run:ident, $size:ident) => {
            match form {
                NUMBER => by_base!($run, $size, NUMBER),
                _ => by_base!($run, $size, REGISTER),
            }
        };
    }
    match (loads, size) {
        (true, WORD) => by_form!(load_arm, WORD),
        (true, BYTE) => by_form!(load_arm, BYTE),
        (true, HALF) => by_short_form!(load_arm, HALF),
        (true, SIGNED_HALF) => by_short_form!(load_arm, SIGNED_HALF),
        (true, _) => by_short_form!(load_arm, SIGNED_BYTE),
        (false, WORD) => by_form!(store_arm, WORD),
        (false, BYTE) => by_form!(store_arm, BYTE),
        (false, _) => by_short_form!(store_arm, HALF),
    }
}

/// SWP: `a` gets what is at `b`, which becomes `c`.
pub fn swap<const SIZE: u8>(m: &mut Console, op: Op, time: Time) -> Time {
    let address = m.cpu.reg(op.b());
    let new = m.cpu.reg(op.c());
    let (old, time) = load_sized::<SIZE>(m, address, time);
    let time = store_sized::<SIZE>(m, address, new, time);
    m.cpu.set_reg(op.a(), old);
    time
}

/// LDM and STM: `imm` has the list, `a` the opcode's bits P, U, S, W, L from bit 4 down.
pub fn block<const LOAD: bool>(m: &mut Console, op: Op, time: Time) -> Time {
    let [before, up, user, write_back] = [16, 8, 4, 2].map(|bit| op.a() & bit != 0);
    let base = m.cpu.reg(op.b());
    // An empty list transfers R15 and counts as sixteen.
    let (list, size) = match op.imm() {
        0 => (1 << 15, 0x40),
        list => (list, 4 * list.count_ones()),
    };
    let end = if up {
        base.wrapping_add(size)
    } else {
        base.wrapping_sub(size)
    };
    let lowest = if up { base } else { end };
    let start = lowest.wrapping_add(if before == up { 4 } else { 0 });
    let other_registers = user && !(LOAD && list >> 15 != 0);
    if LOAD {
        if write_back {
            m.cpu.set_reg(op.b(), end);
        }
        let time = if other_registers {
            load_user_list(m, start, list, time)
        } else {
            load_list(m, start, list, time)
        };
        let time = m.internal(time, 1);
        if list >> 15 == 0 {
            return time;
        }
        let target = m.cpu.r[15];
        if user {
            restore_and_jump(m, target, time)
        } else {
            m.jump(target, time)
        }
    } else {
        m.cpu.r[15] = m.cpu.r[15].wrapping_add(4);
        // The base is written back after the first word went out.
        let base_is_first = list & ((1 << op.b()) - 1) == 0;
        if write_back && !base_is_first {
            m.cpu.set_reg(op.b(), end);
        }
        let time = if other_registers {
            store_user_list(m, start, list, time)
        } else {
            store_list(m, start, list, time)
        };
        if write_back {
            m.cpu.set_reg(op.b(), end);
        }
        time
    }
}

/// With the registers of user mode, whatever the mode is.
fn load_user_list(m: &mut Console, address: u32, list: u32, time: Time) -> Time {
    let own = m.cpu.r;
    let time = load_list(m, address, list, time);
    let loaded = std::mem::replace(&mut m.cpu.r, own);
    for (index, value) in loaded.into_iter().enumerate() {
        if list >> index & 1 != 0 {
            m.cpu.set_user_reg(index, value);
        }
    }
    time
}

fn store_user_list(m: &mut Console, address: u32, list: u32, time: Time) -> Time {
    let own = m.cpu.r;
    let first = if m.cpu.mode == FIQ { 8 } else { 13 };
    for index in first..15 {
        m.cpu.r[index] = match index {
            8..=12 => m.cpu.high[index - 8],
            _ => m.cpu.user_reg(index),
        };
    }
    let time = store_list(m, address, list, time);
    m.cpu.r = own;
    time
}
