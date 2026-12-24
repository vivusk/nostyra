//! Loads and stores. `a` is the register to load or store, `b` the base; the offset is a
//! number, or register `c`.

use crate::code::Op;
use crate::console::Console;
use crate::cpu::Time;
use crate::memory::RAM_END;

pub const WORD: u8 = 0;
pub const HALF: u8 = 1;
pub const BYTE: u8 = 2;
pub const SIGNED_HALF: u8 = 3;
pub const SIGNED_BYTE: u8 = 4;

#[inline(always)]
pub fn load_sized<const SIZE: u8>(m: &mut Console, address: u32, time: Time) -> (u32, Time) {
    match SIZE {
        WORD => m.load32(address, time),
        BYTE => m.load8(address, time),
        HALF => {
            let (value, time) = m.load16(address, time);
            (value.rotate_right(8 * (address & 1)), time)
        }
        // At an odd address only the upper byte arrives.
        SIGNED_HALF if address & 1 == 0 => {
            let (value, time) = m.load16(address, time);
            (value as u16 as i16 as u32, time)
        }
        _ => {
            let (value, time) = m.load8(address, time);
            (value as u8 as i8 as u32, time)
        }
    }
}

#[inline(always)]
pub fn store_sized<const SIZE: u8>(m: &mut Console, address: u32, value: u32, time: Time) -> Time {
    match SIZE {
        WORD => m.store32(address, value, time),
        HALF => m.store16(address, value, time),
        _ => m.store8(address, value, time),
    }
}

/// Loads into a register. The way for plain memory is short; all others are apart.
#[inline(always)]
pub fn load_to<const SIZE: u8>(m: &mut Console, register: u8, address: u32, time: Time) -> Time {
    let loaded = match SIZE {
        WORD => m.load_fast(address, time).map(|(bytes, time)| {
            let value = u32::from_le_bytes(bytes).rotate_right(8 * (address & 3));
            (value, time)
        }),
        HALF if address & 1 == 0 => m
            .load_fast(address, time)
            .map(|(bytes, time)| (u16::from_le_bytes(bytes).into(), time)),
        SIGNED_HALF if address & 1 == 0 => m
            .load_fast(address, time)
            .map(|(bytes, time)| (i16::from_le_bytes(bytes) as u32, time)),
        BYTE => m
            .load_fast(address, time)
            .map(|([byte], time)| (byte.into(), time)),
        SIGNED_BYTE => m
            .load_fast(address, time)
            .map(|([byte], time)| (byte as i8 as u32, time)),
        _ => None,
    };
    match loaded {
        Some((value, time)) => {
            m.cpu.set_reg(register, value);
            time
        }
        None => load_slowly::<SIZE>(m, register, address, time),
    }
}

#[inline(never)]
fn load_slowly<const SIZE: u8>(m: &mut Console, register: u8, address: u32, time: Time) -> Time {
    let (value, time) = load_sized::<SIZE>(m, address, time);
    m.cpu.set_reg(register, value);
    time
}

#[inline(always)]
pub fn store_to<const SIZE: u8>(m: &mut Console, address: u32, value: u32, time: Time) -> Time {
    let stored = match SIZE {
        WORD => m.store_fast(address, value.to_le_bytes(), time),
        HALF => m.store_fast(address, (value as u16).to_le_bytes(), time),
        _ => m.store_fast(address, [value as u8], time),
    };
    match stored {
        Some(time) => time,
        None => store_slowly::<SIZE>(m, address, value, time),
    }
}

#[inline(never)]
fn store_slowly<const SIZE: u8>(m: &mut Console, address: u32, value: u32, time: Time) -> Time {
    store_sized::<SIZE>(m, address, value, time)
}

pub fn load<const SIZE: u8>(m: &mut Console, op: Op, time: Time) -> Time {
    let address = m.cpu.reg(op.b()).wrapping_add(op.imm());
    load_to::<SIZE>(m, op.a(), address, time)
}

pub fn load_indexed<const SIZE: u8>(m: &mut Console, op: Op, time: Time) -> Time {
    let address = m.cpu.reg(op.b()).wrapping_add(m.cpu.reg(op.c()));
    load_to::<SIZE>(m, op.a(), address, time)
}

pub fn store<const SIZE: u8>(m: &mut Console, op: Op, time: Time) -> Time {
    let address = m.cpu.reg(op.b()).wrapping_add(op.imm());
    store_to::<SIZE>(m, address, m.cpu.reg(op.a()), time)
}

pub fn store_indexed<const SIZE: u8>(m: &mut Console, op: Op, time: Time) -> Time {
    let address = m.cpu.reg(op.b()).wrapping_add(m.cpu.reg(op.c()));
    store_to::<SIZE>(m, address, m.cpu.reg(op.a()), time)
}

/// From a fixed address.
pub fn load_at(m: &mut Console, op: Op, time: Time) -> Time {
    let (value, time) = m.load32(op.imm(), time);
    m.cpu.set_reg(op.a(), value);
    time
}

/// A word in the cartridge that was read when the instruction was decoded; `c` is the
/// upper byte of its address.
pub fn load_constant(m: &mut Console, op: Op, mut time: Time) -> Time {
    m.cpu.set_reg(op.a(), op.imm());
    time.clock += u64::from(m.regions[usize::from(op.c())].long) + 1;
    m.after_pause(time, true)
}

/// Reads the registers of a list (bits of `list`) from ascending addresses.
///
/// `registers` puts them where they belong; the time is that of the data only.
#[inline(always)]
pub fn load_list(m: &mut Console, address: u32, list: u32, mut time: Time) -> Time {
    let address = address & !3;
    let count = list.count_ones();
    let region = m.region(address);
    let mut left = list;
    match m.ram_offset(address) {
        Some(at) if at + 64 <= RAM_END => {
            let words = m.memory[at..at + 64].as_chunks::<4>().0;
            for word in words {
                if left == 0 {
                    break;
                }
                m.cpu.r[left.trailing_zeros() as usize & 15] = u32::from_le_bytes(*word);
                left &= left - 1;
            }
        }
        _ => {
            let mut address = address;
            while left != 0 {
                let value = m.read32(address, time.clock);
                m.cpu.r[left.trailing_zeros() as usize & 15] = value;
                left &= left - 1;
                address = address.wrapping_add(4);
            }
        }
    }
    let next = u64::from(count.saturating_sub(1));
    time.clock += u64::from(region.long) + next * u64::from(region.next_long);
    m.after_pause(time, region.cartridge)
}

#[inline(always)]
pub fn store_list(m: &mut Console, address: u32, list: u32, mut time: Time) -> Time {
    let mut address = address & !3;
    let region = m.region(address);
    let count = list.count_ones();
    let mut left = list;
    match m.ram_offset(address) {
        Some(at) if at + 64 <= RAM_END => {
            let words = m.memory[at..at + 64].as_chunks_mut::<4>().0;
            for word in words {
                if left == 0 {
                    break;
                }
                *word = m.cpu.r[left.trailing_zeros() as usize & 15].to_le_bytes();
                left &= left - 1;
            }
            m.ram_changed(at, 4 * count.max(1) as usize);
        }
        _ => {
            while left != 0 {
                let value = m.cpu.r[left.trailing_zeros() as usize & 15];
                m.write32(address, value, time.clock);
                left &= left - 1;
                address = address.wrapping_add(4);
            }
        }
    }
    let next = u64::from(count.saturating_sub(1));
    time.clock += u64::from(region.long) + next * u64::from(region.next_long);
    m.after_pause(time, region.cartridge)
}

// Thumb's block transfers: `imm` is the list, `c` its size in bytes.

pub fn push(m: &mut Console, op: Op, time: Time) -> Time {
    let address = m.cpu.r[13].wrapping_sub(u32::from(op.c()));
    m.cpu.r[13] = address;
    store_list(m, address, op.imm(), time)
}

pub fn pop(m: &mut Console, op: Op, time: Time) -> Time {
    let address = m.cpu.r[13];
    m.cpu.r[13] = address.wrapping_add(u32::from(op.c()));
    let time = load_list(m, address, op.imm(), time);
    m.internal(time, 1)
}

pub fn pop_with_pc(m: &mut Console, op: Op, time: Time) -> Time {
    let time = pop(m, op, time);
    m.jump(m.cpu.r[15], time)
}

pub fn store_ascending(m: &mut Console, op: Op, time: Time) -> Time {
    let address = m.cpu.reg(op.b());
    let end = address.wrapping_add(u32::from(op.c()));
    // The base is written back after the first word: if it is that word, the old one goes
    // out, if it comes later, the new one.
    if op.imm() & ((1 << op.b()) - 1) != 0 {
        m.cpu.set_reg(op.b(), end);
    }
    let time = store_list(m, address, op.imm(), time);
    m.cpu.set_reg(op.b(), end);
    time
}

pub fn load_ascending(m: &mut Console, op: Op, time: Time) -> Time {
    let address = m.cpu.reg(op.b());
    m.cpu
        .set_reg(op.b(), address.wrapping_add(u32::from(op.c())));
    let time = load_list(m, address, op.imm(), time);
    m.internal(time, 1)
}

/// An empty list moves R15 and the base by 16 words.
pub fn load_nothing(m: &mut Console, op: Op, time: Time) -> Time {
    let address = m.cpu.reg(op.b());
    m.cpu.set_reg(op.b(), address.wrapping_add(0x40));
    let time = load_list(m, address, 1 << 15, time);
    m.jump(m.cpu.r[15], time)
}

pub fn store_nothing(m: &mut Console, op: Op, time: Time) -> Time {
    let address = m.cpu.reg(op.b());
    m.cpu.set_reg(op.b(), address.wrapping_add(0x40));
    // R15 is one opcode further on by the time it is stored.
    m.store32(address, m.cpu.r[15].wrapping_add(2), time)
}
