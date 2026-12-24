//! The instruction set.
//!
//! The registers live in local variables while instructions run, so that the compiler can
//! keep them in the computer's registers. Every memory access happens at its own machine
//! cycle: it takes place at `clock`, which then moves on.

use crate::bus::Bus;
use crate::cpu_registers::Registers;
use crate::idle_loop::{count_down, WaitLoop};

/// Why `run` came back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// An event is due.
    Event,
    Halt,
    /// STOP: sleep, or the change to the other speed.
    Sleep,
    /// EI: interrupts are allowed after one more instruction.
    EnableInterrupts,
    /// An opcode that hangs the processor.
    Hang,
}

/// Runs instructions, at least one, until the next event. `repeat_byte` reads the first
/// opcode without moving on, which is what a HALT that does not sleep causes.
pub fn run(registers: &mut Registers, bus: &mut Bus, repeat_byte: bool) -> Stop {
    let mut r = *registers;
    let mut clock = bus.clock;
    let cycle = bus.cycle;
    let mut wait = WaitLoop::new();
    let mut stop = Stop::Event;

    macro_rules! read {
        ($address:expr) => {{
            let address: u16 = $address;
            let value = bus.read(address, clock);
            clock += cycle;
            value
        }};
    }
    macro_rules! write {
        ($address:expr, $value:expr) => {{
            let (address, value): (u16, u8) = ($address, $value);
            wait.disturbed = true;
            clock = bus.write(address, value, clock) + cycle;
        }};
    }
    macro_rules! fetch {
        () => {{
            let value = read!(r.pc);
            r.pc = r.pc.wrapping_add(1);
            value
        }};
    }
    macro_rules! fetch_word {
        () => {{
            let low = fetch!();
            u16::from_le_bytes([low, fetch!()])
        }};
    }
    macro_rules! push {
        ($value:expr) => {{
            r.sp = r.sp.wrapping_sub(1);
            write!(r.sp, $value);
        }};
    }
    macro_rules! pop {
        () => {{
            let value = read!(r.sp);
            r.sp = r.sp.wrapping_add(1);
            value
        }};
    }
    // Going back may close a loop that only waits.
    macro_rules! go_back {
        ($target:expr) => {{
            r.pc = $target;
            clock = wait.closed(&r, clock, bus);
        }};
    }
    macro_rules! jump_relative {
        ($condition:expr) => {{
            let offset = fetch!() as i8;
            if $condition {
                clock += cycle;
                let target = r.pc.wrapping_add_signed(offset.into());
                if offset == -3 || offset == -5 {
                    clock = count_down(&mut r, target, clock, bus);
                }
                if offset < 0 {
                    go_back!(target);
                } else {
                    r.pc = target;
                }
            }
        }};
    }
    macro_rules! jump {
        ($condition:expr) => {{
            let target = fetch_word!();
            if $condition {
                clock += cycle;
                if target < r.pc {
                    go_back!(target);
                } else {
                    r.pc = target;
                }
            }
        }};
    }
    macro_rules! call_to {
        ($target:expr) => {{
            clock += cycle;
            let [low, high] = r.pc.to_le_bytes();
            push!(high);
            push!(low);
            r.pc = $target;
        }};
    }
    macro_rules! call {
        ($condition:expr) => {{
            let target = fetch_word!();
            if $condition {
                call_to!(target);
            }
        }};
    }
    macro_rules! ret {
        () => {{
            let low = pop!();
            r.pc = u16::from_le_bytes([low, pop!()]);
            clock += cycle;
        }};
    }

    let mut opcode = read!(r.pc);
    if !repeat_byte {
        r.pc = r.pc.wrapping_add(1);
    }
    loop {
        match opcode {
            0x00 => {}
            0x40 => {}
            0x41 => r.b = r.c,
            0x42 => r.b = r.d,
            0x43 => r.b = r.e,
            0x44 => r.b = r.h,
            0x45 => r.b = r.l,
            0x46 => r.b = read!(r.hl()),
            0x47 => r.b = r.a,
            0x48 => r.c = r.b,
            0x49 => {}
            0x4a => r.c = r.d,
            0x4b => r.c = r.e,
            0x4c => r.c = r.h,
            0x4d => r.c = r.l,
            0x4e => r.c = read!(r.hl()),
            0x4f => r.c = r.a,
            0x50 => r.d = r.b,
            0x51 => r.d = r.c,
            0x52 => {}
            0x53 => r.d = r.e,
            0x54 => r.d = r.h,
            0x55 => r.d = r.l,
            0x56 => r.d = read!(r.hl()),
            0x57 => r.d = r.a,
            0x58 => r.e = r.b,
            0x59 => r.e = r.c,
            0x5a => r.e = r.d,
            0x5b => {}
            0x5c => r.e = r.h,
            0x5d => r.e = r.l,
            0x5e => r.e = read!(r.hl()),
            0x5f => r.e = r.a,
            0x60 => r.h = r.b,
            0x61 => r.h = r.c,
            0x62 => r.h = r.d,
            0x63 => r.h = r.e,
            0x64 => {}
            0x65 => r.h = r.l,
            0x66 => r.h = read!(r.hl()),
            0x67 => r.h = r.a,
            0x68 => r.l = r.b,
            0x69 => r.l = r.c,
            0x6a => r.l = r.d,
            0x6b => r.l = r.e,
            0x6c => r.l = r.h,
            0x6d => {}
            0x6e => r.l = read!(r.hl()),
            0x6f => r.l = r.a,
            0x70 => write!(r.hl(), r.b),
            0x71 => write!(r.hl(), r.c),
            0x72 => write!(r.hl(), r.d),
            0x73 => write!(r.hl(), r.e),
            0x74 => write!(r.hl(), r.h),
            0x75 => write!(r.hl(), r.l),
            0x77 => write!(r.hl(), r.a),
            0x78 => r.a = r.b,
            0x79 => r.a = r.c,
            0x7a => r.a = r.d,
            0x7b => r.a = r.e,
            0x7c => r.a = r.h,
            0x7d => r.a = r.l,
            0x7e => r.a = read!(r.hl()),
            0x7f => {}
            0x80 => r.add(r.b),
            0x81 => r.add(r.c),
            0x82 => r.add(r.d),
            0x83 => r.add(r.e),
            0x84 => r.add(r.h),
            0x85 => r.add(r.l),
            0x86 => {
                let value = read!(r.hl());
                r.add(value);
            }
            0x87 => r.add(r.a),
            0xc6 => {
                let value = fetch!();
                r.add(value);
            }
            0x88 => r.adc(r.b),
            0x89 => r.adc(r.c),
            0x8a => r.adc(r.d),
            0x8b => r.adc(r.e),
            0x8c => r.adc(r.h),
            0x8d => r.adc(r.l),
            0x8e => {
                let value = read!(r.hl());
                r.adc(value);
            }
            0x8f => r.adc(r.a),
            0xce => {
                let value = fetch!();
                r.adc(value);
            }
            0x90 => r.sub(r.b),
            0x91 => r.sub(r.c),
            0x92 => r.sub(r.d),
            0x93 => r.sub(r.e),
            0x94 => r.sub(r.h),
            0x95 => r.sub(r.l),
            0x96 => {
                let value = read!(r.hl());
                r.sub(value);
            }
            0x97 => r.sub(r.a),
            0xd6 => {
                let value = fetch!();
                r.sub(value);
            }
            0x98 => r.sbc(r.b),
            0x99 => r.sbc(r.c),
            0x9a => r.sbc(r.d),
            0x9b => r.sbc(r.e),
            0x9c => r.sbc(r.h),
            0x9d => r.sbc(r.l),
            0x9e => {
                let value = read!(r.hl());
                r.sbc(value);
            }
            0x9f => r.sbc(r.a),
            0xde => {
                let value = fetch!();
                r.sbc(value);
            }
            0xa0 => r.and(r.b),
            0xa1 => r.and(r.c),
            0xa2 => r.and(r.d),
            0xa3 => r.and(r.e),
            0xa4 => r.and(r.h),
            0xa5 => r.and(r.l),
            0xa6 => {
                let value = read!(r.hl());
                r.and(value);
            }
            0xa7 => r.and(r.a),
            0xe6 => {
                let value = fetch!();
                r.and(value);
            }
            0xa8 => r.xor(r.b),
            0xa9 => r.xor(r.c),
            0xaa => r.xor(r.d),
            0xab => r.xor(r.e),
            0xac => r.xor(r.h),
            0xad => r.xor(r.l),
            0xae => {
                let value = read!(r.hl());
                r.xor(value);
            }
            0xaf => r.xor(r.a),
            0xee => {
                let value = fetch!();
                r.xor(value);
            }
            0xb0 => r.or(r.b),
            0xb1 => r.or(r.c),
            0xb2 => r.or(r.d),
            0xb3 => r.or(r.e),
            0xb4 => r.or(r.h),
            0xb5 => r.or(r.l),
            0xb6 => {
                let value = read!(r.hl());
                r.or(value);
            }
            0xb7 => r.or(r.a),
            0xf6 => {
                let value = fetch!();
                r.or(value);
            }
            0xb8 => r.cp(r.b),
            0xb9 => r.cp(r.c),
            0xba => r.cp(r.d),
            0xbb => r.cp(r.e),
            0xbc => r.cp(r.h),
            0xbd => r.cp(r.l),
            0xbe => {
                let value = read!(r.hl());
                r.cp(value);
            }
            0xbf => r.cp(r.a),
            0xfe => {
                let value = fetch!();
                r.cp(value);
            }
            0x04 => r.b = r.inc(r.b),
            0x05 => r.b = r.dec(r.b),
            0x06 => r.b = fetch!(),
            0x0c => r.c = r.inc(r.c),
            0x0d => r.c = r.dec(r.c),
            0x0e => r.c = fetch!(),
            0x14 => r.d = r.inc(r.d),
            0x15 => r.d = r.dec(r.d),
            0x16 => r.d = fetch!(),
            0x1c => r.e = r.inc(r.e),
            0x1d => r.e = r.dec(r.e),
            0x1e => r.e = fetch!(),
            0x24 => r.h = r.inc(r.h),
            0x25 => r.h = r.dec(r.h),
            0x26 => r.h = fetch!(),
            0x2c => r.l = r.inc(r.l),
            0x2d => r.l = r.dec(r.l),
            0x2e => r.l = fetch!(),
            0x34 => {
                let value = read!(r.hl());
                let value = r.inc(value);
                write!(r.hl(), value);
            }
            0x35 => {
                let value = read!(r.hl());
                let value = r.dec(value);
                write!(r.hl(), value);
            }
            0x36 => {
                let value = fetch!();
                write!(r.hl(), value);
            }
            0x3c => r.a = r.inc(r.a),
            0x3d => r.a = r.dec(r.a),
            0x3e => r.a = fetch!(),
            0x01 => {
                r.c = fetch!();
                r.b = fetch!();
            }
            0x03 => {
                r.set_bc(r.bc().wrapping_add(1));
                clock += cycle;
            }
            0x0b => {
                r.set_bc(r.bc().wrapping_sub(1));
                clock += cycle;
            }
            0x09 => {
                r.add_hl(r.bc());
                clock += cycle;
            }
            0xc1 => {
                r.c = pop!();
                r.b = pop!();
            }
            0xc5 => {
                clock += cycle;
                push!(r.b);
                push!(r.c);
            }
            0x11 => {
                r.e = fetch!();
                r.d = fetch!();
            }
            0x13 => {
                r.set_de(r.de().wrapping_add(1));
                clock += cycle;
            }
            0x1b => {
                r.set_de(r.de().wrapping_sub(1));
                clock += cycle;
            }
            0x19 => {
                r.add_hl(r.de());
                clock += cycle;
            }
            0xd1 => {
                r.e = pop!();
                r.d = pop!();
            }
            0xd5 => {
                clock += cycle;
                push!(r.d);
                push!(r.e);
            }
            0x21 => {
                r.l = fetch!();
                r.h = fetch!();
            }
            0x23 => {
                r.set_hl(r.hl().wrapping_add(1));
                clock += cycle;
            }
            0x2b => {
                r.set_hl(r.hl().wrapping_sub(1));
                clock += cycle;
            }
            0x29 => {
                r.add_hl(r.hl());
                clock += cycle;
            }
            0xe1 => {
                r.l = pop!();
                r.h = pop!();
            }
            0xe5 => {
                clock += cycle;
                push!(r.h);
                push!(r.l);
            }
            0x31 => r.sp = fetch_word!(),
            0x33 => {
                r.sp = r.sp.wrapping_add(1);
                clock += cycle;
            }
            0x3b => {
                r.sp = r.sp.wrapping_sub(1);
                clock += cycle;
            }
            0x39 => {
                r.add_hl(r.sp);
                clock += cycle;
            }
            0x20 => jump_relative!(!r.is_zero()),
            0xc2 => jump!(!r.is_zero()),
            0xc4 => call!(!r.is_zero()),
            0xc0 => {
                clock += cycle;
                if !r.is_zero() {
                    ret!();
                }
            }
            0x28 => jump_relative!(r.is_zero()),
            0xca => jump!(r.is_zero()),
            0xcc => call!(r.is_zero()),
            0xc8 => {
                clock += cycle;
                if r.is_zero() {
                    ret!();
                }
            }
            0x30 => jump_relative!(r.carry == 0),
            0xd2 => jump!(r.carry == 0),
            0xd4 => call!(r.carry == 0),
            0xd0 => {
                clock += cycle;
                if r.carry == 0 {
                    ret!();
                }
            }
            0x38 => jump_relative!(r.carry != 0),
            0xda => jump!(r.carry != 0),
            0xdc => call!(r.carry != 0),
            0xd8 => {
                clock += cycle;
                if r.carry != 0 {
                    ret!();
                }
            }
            0xc7 => call_to!(0x00),
            0xcf => call_to!(0x08),
            0xd7 => call_to!(0x10),
            0xdf => call_to!(0x18),
            0xe7 => call_to!(0x20),
            0xef => call_to!(0x28),
            0xf7 => call_to!(0x30),
            0xff => call_to!(0x38),
            0x02 => write!(r.bc(), r.a),
            0x12 => write!(r.de(), r.a),
            0x0a => r.a = read!(r.bc()),
            0x1a => r.a = read!(r.de()),
            0x22 => {
                let address = r.hl();
                r.set_hl(address.wrapping_add(1));
                write!(address, r.a);
            }
            0x32 => {
                let address = r.hl();
                r.set_hl(address.wrapping_sub(1));
                write!(address, r.a);
            }
            0x2a => {
                let address = r.hl();
                r.set_hl(address.wrapping_add(1));
                r.a = read!(address);
            }
            0x3a => {
                let address = r.hl();
                r.set_hl(address.wrapping_sub(1));
                r.a = read!(address);
            }
            0x08 => {
                let address = fetch_word!();
                let [low, high] = r.sp.to_le_bytes();
                write!(address, low);
                write!(address.wrapping_add(1), high);
            }
            0x07 => r.rotate_a(r.a >> 7, 0),
            0x17 => r.rotate_a(r.carry, 0),
            0x0f => r.rotate_a(r.a & 1, 1),
            0x1f => r.rotate_a(r.carry, 1),
            0x27 => r.decimal_adjust(),
            0x2f => r.complement(),
            0x37 => r.set_carry(1),
            0x3f => r.set_carry(r.carry ^ 1),
            0x18 => jump_relative!(true),
            0xc3 => jump!(true),
            0xe9 => r.pc = r.hl(),
            0xcd => call!(true),
            0xc9 => ret!(),
            0xd9 => {
                ret!();
                bus.ime = true;
                bus.reschedule();
            }
            0xe0 => {
                let address = 0xFF00 | u16::from(fetch!());
                write!(address, r.a);
            }
            0xf0 => {
                let address = 0xFF00 | u16::from(fetch!());
                r.a = read!(address);
            }
            0xe2 => write!(0xFF00 | u16::from(r.c), r.a),
            0xf2 => r.a = read!(0xFF00 | u16::from(r.c)),
            0xea => {
                let address = fetch_word!();
                write!(address, r.a);
            }
            0xfa => {
                let address = fetch_word!();
                r.a = read!(address);
            }
            0xf1 => {
                let flags = pop!();
                r.set_flags(flags);
                r.a = pop!();
            }
            0xf5 => {
                clock += cycle;
                push!(r.a);
                push!(r.flags());
            }
            0xe8 => {
                let offset = fetch!();
                r.sp = r.sp_plus(offset);
                clock += 2 * cycle;
            }
            0xf8 => {
                let offset = fetch!();
                let sum = r.sp_plus(offset);
                r.set_hl(sum);
                clock += cycle;
            }
            0xf9 => {
                r.sp = r.hl();
                clock += cycle;
            }
            0xcb => {
                let opcode = fetch!();
                let memory = opcode & 7 == 6;
                let value = if memory { read!(r.hl()) } else { r.get(opcode) };
                let result = r.prefixed(opcode, value);
                // BIT only looks.
                if opcode & 0xC0 != 0x40 {
                    if memory {
                        write!(r.hl(), result);
                    } else {
                        r.set(opcode, result);
                    }
                }
            }
            0xf3 => {
                bus.ime = false;
                r.enabling = false;
                bus.reschedule();
            }
            0xfb => {
                if !bus.ime && !r.enabling {
                    stop = Stop::EnableInterrupts;
                    break;
                }
            }
            0x76 => {
                stop = Stop::Halt;
                break;
            }
            0x10 => {
                r.pc = r.pc.wrapping_add(1);
                stop = Stop::Sleep;
                break;
            }
            0xd3 | 0xdb | 0xdd | 0xe3 | 0xe4 | 0xeb | 0xec | 0xed | 0xf4 | 0xfc | 0xfd => {
                stop = Stop::Hang;
                break;
            }
        }
        if clock >= bus.next_event {
            break;
        }
        opcode = fetch!();
    }
    *registers = r;
    bus.clock = clock;
    stop
}
