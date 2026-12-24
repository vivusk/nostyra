//! The BIOS functions that take their time: copying, unpacking and matrices.
//!
//! Each step does a piece and leaves the next one's start in the registers. `R2` and `R14`
//! come back from the stack at the end; R4 and up go there first if a function needs them.

use crate::bios::{finish, reset_memory, soft_reset, wait_for_interrupt, SECOND_PART};
use crate::bios_math::sine;
use crate::console::Console;
use crate::cpu::Time;

pub fn run(m: &mut Console, address: u32, time: Time) -> Time {
    let first = address < SECOND_PART;
    let number = address >> 2 & 0xFF;
    match number {
        0x00 => soft_reset(m, time),
        0x01 => reset_memory(m, time),
        0x03 | 0x27 => {
            m.halted = true;
            finish(m, time)
        }
        0x04 => wait_for_interrupt(m, first, time),
        0x05 => {
            (m.cpu.r[0], m.cpu.r[1]) = (1, 1);
            wait_for_interrupt(m, first, time)
        }
        0x0B => copy(m, first, time),
        0x0C => copy_fast(m, first, time),
        0x0E => background_matrix(m, time),
        0x0F => sprite_matrix(m, time),
        0x10 => unpack_bits(m, time),
        0x11 | 0x12 => unpack_lz77(m, first, number, time),
        0x13 => unpack_huffman(m, first, time),
        0x14 | 0x15 => unpack_runs(m, first, number, time),
        0x16..=0x18 => unpack_differences(m, first, number, time),
        // The hardware's reset button.
        0x26 => {
            m.run_timers(time.clock);
            m.sound.finish(time.clock);
            m.reset_at(time.clock);
            m.time
        }
        _ => finish(m, time),
    }
}

/// Runs the function's second part again, or for the first time.
fn again(m: &mut Console, number: u32, time: Time) -> Time {
    m.go_on_at(SECOND_PART + 4 * number, time)
}

/// The BIOS does not copy itself.
fn is_in_bios(address: u32) -> bool {
    address & 0x0E00_0000 == 0
}

/// SWI 0x0B: R0 to R1, R2 units. Bit 24 of R2 fills, bit 26 takes words.
fn copy(m: &mut Console, first: bool, mut time: Time) -> Time {
    let words = m.cpu.r[2] >> 26 & 1 != 0;
    let fills = m.cpu.r[2] >> 24 & 1 != 0;
    let size = if words { 4 } else { 2 };
    if first {
        m.cpu.r[0] &= !(size - 1);
        m.cpu.r[1] &= !(size - 1);
        if is_in_bios(m.cpu.r[0]) {
            return finish(m, time);
        }
        time.clock += 20;
        if fills {
            // The value stays in R3.
            m.cpu.r[3] = if words {
                m.read32(m.cpu.r[0], time.clock)
            } else {
                u32::from(m.read16(m.cpu.r[0], time.clock))
            };
        }
    }
    let [source, target] = [0, 1].map(|i| m.region(m.cpu.r[i]));
    let (read, write) = if words {
        (source.long, target.long)
    } else {
        (source.short, target.short)
    };
    let cycles = u64::from(write) + if fills { 5 } else { 7 + u64::from(read) };
    let mut left = m.cpu.r[2] & 0x1F_FFFF;
    while left > 0 {
        let (from, to) = (m.cpu.r[0], m.cpu.r[1]);
        if words {
            if !fills {
                m.cpu.r[3] = m.read32(from, time.clock);
            }
            m.write32(to, m.cpu.r[3], time.clock);
        } else {
            if !fills {
                m.cpu.r[3] = u32::from(m.read16(from, time.clock));
            }
            m.write16(to, m.cpu.r[3] as u16, time.clock);
        }
        if !fills {
            m.cpu.r[0] = from.wrapping_add(size);
        }
        m.cpu.r[1] = to.wrapping_add(size);
        left -= 1;
        time.clock += cycles;
        if time.clock >= m.next_event {
            break;
        }
    }
    if left == 0 {
        return finish(m, time);
    }
    m.cpu.r[2] = m.cpu.r[2] & !0x1F_FFFF | left;
    again(m, 0x0B, time)
}

/// SWI 0x0C: words, eight at a time.
fn copy_fast(m: &mut Console, first: bool, mut time: Time) -> Time {
    let fills = m.cpu.r[2] >> 24 & 1 != 0;
    if first {
        m.cpu.r[0] &= !3;
        m.cpu.r[1] &= !3;
        if is_in_bios(m.cpu.r[0]) {
            return finish(m, time);
        }
        time.clock += 30;
        if fills {
            m.cpu.r[3] = m.read32(m.cpu.r[0], time.clock);
        }
    }
    let [source, target] = [0, 1].map(|i| m.region(m.cpu.r[i]));
    let mut cycles = 6 + u64::from(target.long) + 7 * u64::from(target.next_long);
    if !fills {
        cycles += 2 + u64::from(source.long) + 7 * u64::from(source.next_long);
    }
    let mut left = (m.cpu.r[2] & 0x1F_FFFF).next_multiple_of(8);
    while left > 0 {
        for _ in 0..8 {
            if !fills {
                m.cpu.r[3] = m.read32(m.cpu.r[0], time.clock);
                m.cpu.r[0] = m.cpu.r[0].wrapping_add(4);
            }
            m.write32(m.cpu.r[1], m.cpu.r[3], time.clock);
            m.cpu.r[1] = m.cpu.r[1].wrapping_add(4);
        }
        left -= 8;
        time.clock += cycles;
        if time.clock >= m.next_event {
            break;
        }
    }
    if left == 0 {
        return finish(m, time);
    }
    m.cpu.r[2] = m.cpu.r[2] & !0x1F_FFFF | left;
    again(m, 0x0C, time)
}

fn signed16(m: &mut Console, address: u32, clock: u64) -> i32 {
    i32::from(m.read16(address, clock) as i16)
}

/// Scale and angle to the four numbers of a matrix.
fn matrix(scale: [i32; 2], angle: u16) -> [i32; 4] {
    let angle = (angle >> 8) as u8;
    let (sin, cos) = (sine(angle), sine(angle.wrapping_add(64)));
    [
        (scale[0] * cos) >> 14,
        -((scale[0] * sin) >> 14),
        (scale[1] * sin) >> 14,
        (scale[1] * cos) >> 14,
    ]
}

/// SWI 0x0E: for a background, R2 times.
fn background_matrix(m: &mut Console, mut time: Time) -> Time {
    let clock = time.clock;
    for _ in 0..m.cpu.r[2] & 0xFFFF {
        let (from, to) = (m.cpu.r[0], m.cpu.r[1]);
        let origin = [0, 4].map(|at| m.read32(from.wrapping_add(at), clock) as i32);
        let center = [8, 10].map(|at| signed16(m, from.wrapping_add(at), clock));
        let scale = [12, 14].map(|at| signed16(m, from.wrapping_add(at), clock));
        let angle = m.read16(from.wrapping_add(16), clock);
        let [a, b, c, d] = matrix(scale, angle);
        for (at, value) in (0..).step_by(2).zip([a, b, c, d]) {
            m.write16(to.wrapping_add(at), value as u16, clock);
        }
        let start = |origin: i32, x: i32, y: i32| {
            origin
                .wrapping_sub(x.wrapping_mul(center[0]))
                .wrapping_sub(y.wrapping_mul(center[1]))
        };
        m.write32(to.wrapping_add(8), start(origin[0], a, b) as u32, clock);
        m.write32(to.wrapping_add(12), start(origin[1], c, d) as u32, clock);
        m.cpu.r[0] = from.wrapping_add(20);
        m.cpu.r[1] = to.wrapping_add(16);
        time.clock += 110;
    }
    finish(m, time)
}

/// SWI 0x0F: for sprites, R2 times, with results R3 bytes apart.
fn sprite_matrix(m: &mut Console, mut time: Time) -> Time {
    let clock = time.clock;
    let apart = m.cpu.r[3];
    for _ in 0..m.cpu.r[2] & 0xFFFF {
        let (from, mut to) = (m.cpu.r[0], m.cpu.r[1]);
        let scale = [0, 2].map(|at| signed16(m, from.wrapping_add(at), clock));
        let angle = m.read16(from.wrapping_add(4), clock);
        for value in matrix(scale, angle) {
            m.write16(to, value as u16, clock);
            to = to.wrapping_add(apart);
        }
        m.cpu.r[0] = from.wrapping_add(8);
        m.cpu.r[1] = to;
        time.clock += 80;
    }
    finish(m, time)
}

/// SWI 0x10: widens numbers of 1, 2, 4 or 8 bits. In one go: this is for small fonts.
fn unpack_bits(m: &mut Console, mut time: Time) -> Time {
    let clock = time.clock;
    let info = m.cpu.r[2];
    let length = m.read16(info, clock);
    let [from_width, to_width] =
        [2, 3].map(|at| u32::from(m.read8(info.wrapping_add(at), clock)).clamp(1, 32));
    let offset = m.read32(info.wrapping_add(4), clock);
    let (mut word, mut filled) = (0u32, 0);
    for _ in 0..length {
        let byte = u32::from(m.read8(m.cpu.r[0], clock));
        m.cpu.r[0] = m.cpu.r[0].wrapping_add(1);
        for at in (0..8).step_by(from_width.min(8) as usize) {
            let value = byte >> at & ((1u64 << from_width) - 1) as u32;
            // Bit 31 of the offset says that zeros get it, too.
            let wide = if value != 0 || offset >> 31 != 0 {
                value.wrapping_add(offset & 0x7FFF_FFFF)
            } else {
                0
            };
            word |= wide.wrapping_shl(filled);
            filled += to_width;
            if filled >= 32 {
                m.write32(m.cpu.r[1], word, clock);
                m.cpu.r[1] = m.cpu.r[1].wrapping_add(4);
                (word, filled) = (0, 0);
            }
            time.clock += 12;
        }
        time.clock += 10;
    }
    finish(m, time)
}

/// The way out of the unpacking functions. For video memory, which has no byte writes, one
/// byte waits for the next: it is in R3 from bit 16 on, and bit 24 says that it is there.
fn put(m: &mut Console, value: u8, by_halves: bool, clock: u64) {
    let to = m.cpu.r[1];
    if !by_halves {
        m.write8(to, value, clock);
    } else if to & 1 != 0 {
        let waiting = m.cpu.r[3] >> 16;
        m.write16(
            to & !1,
            u16::from(value) << 8 | (waiting & 0xFF) as u16,
            clock,
        );
        m.cpu.r[3] &= 0xFFFF;
    } else {
        m.cpu.r[3] = m.cpu.r[3] & 0xFFFF | 1 << 24 | u32::from(value) << 16;
    }
    m.cpu.r[1] = to.wrapping_add(1);
    m.cpu.r[2] -= 1;
}

/// Reads a byte written before, which may still wait.
fn look_back(m: &mut Console, distance: u32, by_halves: bool, clock: u64) -> u8 {
    let from = m.cpu.r[1].wrapping_sub(distance);
    if by_halves && m.cpu.r[3] >> 24 != 0 && distance == 1 {
        return (m.cpu.r[3] >> 16) as u8;
    }
    m.read8(from, clock)
}

fn next_byte(m: &mut Console, clock: u64) -> u8 {
    let from = m.cpu.r[0];
    m.cpu.r[0] = from.wrapping_add(1);
    m.read8(from, clock)
}

/// The header of packed data: the size goes to R2. False if there is nothing to do.
fn read_header(m: &mut Console, clock: u64) -> bool {
    if is_in_bios(m.cpu.r[0]) {
        return false;
    }
    m.cpu.r[0] &= !3;
    let header = m.read32(m.cpu.r[0], clock);
    m.cpu.r[0] = m.cpu.r[0].wrapping_add(4);
    m.cpu.r[2] = header >> 8;
    m.cpu.r[3] = 0;
    m.cpu.r[2] != 0
}

/// Loops of about this many clocks per byte, apart from memory.
const PER_BYTE: u64 = 14;

/// SWI 0x11 and 0x12. R3 has the flags left (bits 0 to 7) and their number (8 to 11).
fn unpack_lz77(m: &mut Console, first: bool, number: u32, mut time: Time) -> Time {
    let by_halves = number == 0x12;
    if first {
        if !read_header(m, time.clock) {
            return finish(m, time);
        }
        time.clock += 30;
    }
    let read = u64::from(m.region(m.cpu.r[0]).short);
    let target = m.region(m.cpu.r[1]);
    let write = u64::from(target.short);
    while m.cpu.r[2] > 0 {
        if m.cpu.r[3] >> 8 & 15 == 0 {
            let flags = u32::from(next_byte(m, time.clock));
            m.cpu.r[3] = m.cpu.r[3] & !0xFFF | 8 << 8 | flags;
            time.clock += 8 + read;
        }
        let packed = m.cpu.r[3] & 0x80 != 0;
        let flags = m.cpu.r[3] & 0xFFF;
        m.cpu.r[3] = m.cpu.r[3] & !0xFFF | ((flags >> 8) - 1) << 8 | flags << 1 & 0xFF;
        if packed {
            let high = u32::from(next_byte(m, time.clock));
            let low = u32::from(next_byte(m, time.clock));
            let distance = ((high & 15) << 8 | low) + 1;
            let length = (high >> 4) + 3;
            time.clock += 20 + 2 * read;
            for _ in 0..length.min(m.cpu.r[2]) {
                let value = look_back(m, distance, by_halves, time.clock);
                put(m, value, by_halves, time.clock);
                time.clock += PER_BYTE - 2 + 2 * write;
            }
        } else {
            let value = next_byte(m, time.clock);
            put(m, value, by_halves, time.clock);
            time.clock += PER_BYTE + read + write;
        }
        if time.clock >= m.next_event && m.cpu.r[2] > 0 {
            return again(m, number, time);
        }
    }
    finish(m, time)
}

/// SWI 0x14 and 0x15.
fn unpack_runs(m: &mut Console, first: bool, number: u32, mut time: Time) -> Time {
    let by_halves = number == 0x15;
    if first {
        if !read_header(m, time.clock) {
            return finish(m, time);
        }
        time.clock += 30;
    }
    let read = u64::from(m.region(m.cpu.r[0]).short);
    let write = u64::from(m.region(m.cpu.r[1]).short);
    while m.cpu.r[2] > 0 {
        let flag = next_byte(m, time.clock);
        let count = u32::from(flag & 0x7F);
        time.clock += 15 + read;
        if flag & 0x80 != 0 {
            let value = next_byte(m, time.clock);
            for _ in 0..(count + 3).min(m.cpu.r[2]) {
                put(m, value, by_halves, time.clock);
                time.clock += PER_BYTE - 4 + write;
            }
        } else {
            for _ in 0..(count + 1).min(m.cpu.r[2]) {
                let value = next_byte(m, time.clock);
                put(m, value, by_halves, time.clock);
                time.clock += PER_BYTE + read + write;
            }
        }
        if time.clock >= m.next_event && m.cpu.r[2] > 0 {
            return again(m, number, time);
        }
    }
    finish(m, time)
}

/// SWI 0x16 to 0x18: each number is the difference to the one before. R3 has the last.
fn unpack_differences(m: &mut Console, first: bool, number: u32, mut time: Time) -> Time {
    if first {
        if !read_header(m, time.clock) {
            return finish(m, time);
        }
        time.clock += 30;
    }
    let read = u64::from(m.region(m.cpu.r[0]).short);
    let write = u64::from(m.region(m.cpu.r[1]).short);
    while m.cpu.r[2] > 0 {
        match number {
            0x18 => {
                let from = m.cpu.r[0];
                m.cpu.r[0] = from.wrapping_add(2);
                let value = m.read16(from, time.clock).wrapping_add(m.cpu.r[3] as u16);
                m.cpu.r[3] = u32::from(value);
                m.write16(m.cpu.r[1], value, time.clock);
                m.cpu.r[1] = m.cpu.r[1].wrapping_add(2);
                m.cpu.r[2] = m.cpu.r[2].saturating_sub(2);
            }
            _ => {
                let value = next_byte(m, time.clock).wrapping_add(m.cpu.r[3] as u8);
                m.cpu.r[3] = m.cpu.r[3] & !0xFF | u32::from(value);
                put(m, value, number == 0x17, time.clock);
                m.cpu.r[3] = m.cpu.r[3] & !0xFF | u32::from(value);
            }
        }
        time.clock += PER_BYTE - 4 + read + write;
        if time.clock >= m.next_event && m.cpu.r[2] > 0 {
            return again(m, number, time);
        }
    }
    finish(m, time)
}

/// SWI 0x13. R4 = address of the tree's root, R5 = bits per number, R6 = bits left of the
/// input word, R7 = its number, R8 = the node reached, R9 = output word, R10 = bits in it.
fn unpack_huffman(m: &mut Console, first: bool, mut time: Time) -> Time {
    const KEPT: std::ops::Range<usize> = 4..11;
    let restore = |m: &mut Console| {
        for register in KEPT {
            let value = m.read32(m.cpu.r[13], 0);
            m.cpu.r[register] = value;
            m.cpu.r[13] = m.cpu.r[13].wrapping_add(4);
        }
    };
    if first {
        let clock = time.clock;
        let bits = u32::from(m.read8(m.cpu.r[0] & !3, clock) & 15);
        if !read_header(m, clock) {
            return finish(m, time);
        }
        for register in KEPT.rev() {
            let value = m.cpu.r[register];
            m.cpu.r[13] = m.cpu.r[13].wrapping_sub(4);
            m.write32(m.cpu.r[13], value, clock);
        }
        let tree = m.cpu.r[0];
        let size = u32::from(m.read8(tree, clock));
        m.cpu.r[0] = tree.wrapping_add(2 * (size + 1));
        let root = tree.wrapping_add(1);
        m.cpu.r[KEPT].copy_from_slice(&[root, bits.max(1), 0, 0, root, 0, 0]);
        time.clock += 60;
    }
    let read = u64::from(m.region(m.cpu.r[0]).long);
    let read_node = u64::from(m.region(m.cpu.r[4]).short);
    while m.cpu.r[2] > 0 {
        if m.cpu.r[6] == 0 {
            m.cpu.r[7] = m.read32(m.cpu.r[0], time.clock);
            m.cpu.r[0] = m.cpu.r[0].wrapping_add(4);
            m.cpu.r[6] = 32;
            time.clock += 8 + read;
        }
        m.cpu.r[6] -= 1;
        let right = m.cpu.r[7] >> m.cpu.r[6].min(31) & 1;
        let at = m.cpu.r[8];
        let node = u32::from(m.read8(at, time.clock));
        let next = (at & !1)
            .wrapping_add(2 * (node & 0x3F) + 2)
            .wrapping_add(right);
        m.cpu.r[8] = next;
        time.clock += 16 + read_node;
        if node << right & 0x80 != 0 {
            let bits = m.cpu.r[5];
            let value = u32::from(m.read8(next, time.clock));
            m.cpu.r[9] = value.wrapping_shl(32 - bits.min(31)) | m.cpu.r[9].wrapping_shr(bits);
            m.cpu.r[10] += bits;
            m.cpu.r[8] = m.cpu.r[4];
            time.clock += 10 + read_node;
            if m.cpu.r[10] >= 32 {
                m.write32(m.cpu.r[1], m.cpu.r[9], time.clock);
                m.cpu.r[1] = m.cpu.r[1].wrapping_add(4);
                m.cpu.r[10] = 0;
                m.cpu.r[2] = m.cpu.r[2].saturating_sub(4);
                time.clock += 8;
            }
        }
        if time.clock >= m.next_event && m.cpu.r[2] > 0 {
            return again(m, 0x13, time);
        }
    }
    restore(m);
    finish(m, time)
}
