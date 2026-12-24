//! The instruction set.
//!
//! The registers live in local variables while instructions run, so that the compiler can
//! keep them in the computer's registers. Every memory access happens at its own machine
//! cycle: it takes place at `clock`, which then moves on.

use crate::bus::Bus;
use crate::cpu_registers::{Flags, Registers};
use crate::idle_loop::count_down;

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
    // Variables of their own, whose address nobody takes: only then does the compiler keep
    // them in the computer's registers.
    let Registers {
        mut a,
        mut flags,
        mut bc,
        mut de,
        mut hl,
        mut sp,
        mut pc,
    } = *registers;
    let mut clock = bus.clock;
    let cycle = bus.cycle;
    bus.wait.disturbed = true;

    macro_rules! registers {
        () => {
            Registers {
                a,
                flags,
                bc,
                de,
                hl,
                sp,
                pc,
            }
        };
    }
    macro_rules! get {
        (a) => {
            a
        };
        (b) => {
            (bc >> 8) as u8
        };
        (c) => {
            bc as u8
        };
        (d) => {
            (de >> 8) as u8
        };
        (e) => {
            de as u8
        };
        (h) => {
            (hl >> 8) as u8
        };
        (l) => {
            hl as u8
        };
    }
    macro_rules! set {
        (a, $value:expr) => {
            a = $value
        };
        (b, $value:expr) => {
            set!(high bc, $value)
        };
        (c, $value:expr) => {
            set!(low bc, $value)
        };
        (d, $value:expr) => {
            set!(high de, $value)
        };
        (e, $value:expr) => {
            set!(low de, $value)
        };
        (h, $value:expr) => {
            set!(high hl, $value)
        };
        (l, $value:expr) => {
            set!(low hl, $value)
        };
        (high $pair:ident, $value:expr) => {{
            let value: u8 = $value;
            $pair = $pair & 0xFF | u16::from(value) << 8;
        }};
        (low $pair:ident, $value:expr) => {{
            let value: u8 = $value;
            $pair = $pair & 0xFF00 | u16::from(value);
        }};
    }
    // Arithmetic with A.
    macro_rules! calculate {
        ($flags:expr) => {{
            flags = $flags;
            a = flags.result;
        }};
    }
    macro_rules! add {
        ($value:expr) => {
            calculate!(Flags::add(a, $value, 0))
        };
    }
    macro_rules! adc {
        ($value:expr) => {
            calculate!(Flags::add(a, $value, flags.carry))
        };
    }
    macro_rules! sub {
        ($value:expr) => {
            calculate!(Flags::subtract(a, $value, 0))
        };
    }
    macro_rules! sbc {
        ($value:expr) => {
            calculate!(Flags::subtract(a, $value, flags.carry))
        };
    }
    macro_rules! and {
        ($value:expr) => {
            calculate!(Flags::logic(a & $value, 0x10))
        };
    }
    macro_rules! or {
        ($value:expr) => {
            calculate!(Flags::logic(a | $value, 0))
        };
    }
    macro_rules! xor {
        ($value:expr) => {
            calculate!(Flags::logic(a ^ $value, 0))
        };
    }
    macro_rules! cp {
        ($value:expr) => {
            flags = Flags::subtract(a, $value, 0)
        };
    }
    macro_rules! inc {
        ($register:ident) => {{
            flags = flags.increment(get!($register));
            set!($register, flags.result);
        }};
    }
    macro_rules! dec {
        ($register:ident) => {{
            flags = flags.decrement(get!($register));
            set!($register, flags.result);
        }};
    }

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
            bus.wait.disturbed = true;
            clock = bus.write(address, value, clock) + cycle;
        }};
    }
    macro_rules! fetch {
        () => {{
            let value = read!(pc);
            pc = pc.wrapping_add(1);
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
            sp = sp.wrapping_sub(1);
            write!(sp, $value);
        }};
    }
    macro_rules! pop {
        () => {{
            let value = read!(sp);
            sp = sp.wrapping_add(1);
            value
        }};
    }
    // Going back may close a loop that only waits.
    macro_rules! go_back {
        ($target:expr) => {{
            pc = $target;
            clock = bus.close_loop(registers!(), clock);
        }};
    }
    macro_rules! jump_relative {
        ($condition:expr) => {{
            let offset = fetch!() as i8;
            if $condition {
                clock += cycle;
                let target = pc.wrapping_add_signed(offset.into());
                if offset == -3 || offset == -5 {
                    let mut counted = registers!();
                    clock = count_down(&mut counted, target, clock, bus);
                    Registers {
                        a,
                        flags,
                        bc,
                        de,
                        hl,
                        ..
                    } = counted;
                }
                if offset < 0 {
                    go_back!(target);
                } else {
                    pc = target;
                }
            }
        }};
    }
    macro_rules! jump {
        ($condition:expr) => {{
            let target = fetch_word!();
            if $condition {
                clock += cycle;
                if target < pc {
                    go_back!(target);
                } else {
                    pc = target;
                }
            }
        }};
    }
    macro_rules! call_to {
        ($target:expr) => {{
            clock += cycle;
            let [low, high] = pc.to_le_bytes();
            push!(high);
            push!(low);
            pc = $target;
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
            pc = u16::from_le_bytes([low, pop!()]);
            clock += cycle;
        }};
    }

    let mut opcode = read!(pc);
    if !repeat_byte {
        pc = pc.wrapping_add(1);
    }
    let stop = loop {
        match opcode {
            0x00 => {}
            0x40 => {}
            0x41 => set!(b, get!(c)),
            0x42 => set!(b, get!(d)),
            0x43 => set!(b, get!(e)),
            0x44 => set!(b, get!(h)),
            0x45 => set!(b, get!(l)),
            0x46 => set!(b, read!(hl)),
            0x47 => set!(b, a),
            0x48 => set!(c, get!(b)),
            0x49 => {}
            0x4a => set!(c, get!(d)),
            0x4b => set!(c, get!(e)),
            0x4c => set!(c, get!(h)),
            0x4d => set!(c, get!(l)),
            0x4e => set!(c, read!(hl)),
            0x4f => set!(c, a),
            0x50 => set!(d, get!(b)),
            0x51 => set!(d, get!(c)),
            0x52 => {}
            0x53 => set!(d, get!(e)),
            0x54 => set!(d, get!(h)),
            0x55 => set!(d, get!(l)),
            0x56 => set!(d, read!(hl)),
            0x57 => set!(d, a),
            0x58 => set!(e, get!(b)),
            0x59 => set!(e, get!(c)),
            0x5a => set!(e, get!(d)),
            0x5b => {}
            0x5c => set!(e, get!(h)),
            0x5d => set!(e, get!(l)),
            0x5e => set!(e, read!(hl)),
            0x5f => set!(e, a),
            0x60 => set!(h, get!(b)),
            0x61 => set!(h, get!(c)),
            0x62 => set!(h, get!(d)),
            0x63 => set!(h, get!(e)),
            0x64 => {}
            0x65 => set!(h, get!(l)),
            0x66 => set!(h, read!(hl)),
            0x67 => set!(h, a),
            0x68 => set!(l, get!(b)),
            0x69 => set!(l, get!(c)),
            0x6a => set!(l, get!(d)),
            0x6b => set!(l, get!(e)),
            0x6c => set!(l, get!(h)),
            0x6d => {}
            0x6e => set!(l, read!(hl)),
            0x6f => set!(l, a),
            0x70 => write!(hl, get!(b)),
            0x71 => write!(hl, get!(c)),
            0x72 => write!(hl, get!(d)),
            0x73 => write!(hl, get!(e)),
            0x74 => write!(hl, get!(h)),
            0x75 => write!(hl, get!(l)),
            0x77 => write!(hl, a),
            0x78 => a = get!(b),
            0x79 => a = get!(c),
            0x7a => a = get!(d),
            0x7b => a = get!(e),
            0x7c => a = get!(h),
            0x7d => a = get!(l),
            0x7e => a = read!(hl),
            0x7f => {}
            0x80 => add!(get!(b)),
            0x81 => add!(get!(c)),
            0x82 => add!(get!(d)),
            0x83 => add!(get!(e)),
            0x84 => add!(get!(h)),
            0x85 => add!(get!(l)),
            0x86 => {
                let value = read!(hl);
                add!(value);
            }
            0x87 => add!(a),
            0xc6 => {
                let value = fetch!();
                add!(value);
            }
            0x88 => adc!(get!(b)),
            0x89 => adc!(get!(c)),
            0x8a => adc!(get!(d)),
            0x8b => adc!(get!(e)),
            0x8c => adc!(get!(h)),
            0x8d => adc!(get!(l)),
            0x8e => {
                let value = read!(hl);
                adc!(value);
            }
            0x8f => adc!(a),
            0xce => {
                let value = fetch!();
                adc!(value);
            }
            0x90 => sub!(get!(b)),
            0x91 => sub!(get!(c)),
            0x92 => sub!(get!(d)),
            0x93 => sub!(get!(e)),
            0x94 => sub!(get!(h)),
            0x95 => sub!(get!(l)),
            0x96 => {
                let value = read!(hl);
                sub!(value);
            }
            0x97 => sub!(a),
            0xd6 => {
                let value = fetch!();
                sub!(value);
            }
            0x98 => sbc!(get!(b)),
            0x99 => sbc!(get!(c)),
            0x9a => sbc!(get!(d)),
            0x9b => sbc!(get!(e)),
            0x9c => sbc!(get!(h)),
            0x9d => sbc!(get!(l)),
            0x9e => {
                let value = read!(hl);
                sbc!(value);
            }
            0x9f => sbc!(a),
            0xde => {
                let value = fetch!();
                sbc!(value);
            }
            0xa0 => and!(get!(b)),
            0xa1 => and!(get!(c)),
            0xa2 => and!(get!(d)),
            0xa3 => and!(get!(e)),
            0xa4 => and!(get!(h)),
            0xa5 => and!(get!(l)),
            0xa6 => {
                let value = read!(hl);
                and!(value);
            }
            0xa7 => and!(a),
            0xe6 => {
                let value = fetch!();
                and!(value);
            }
            0xa8 => xor!(get!(b)),
            0xa9 => xor!(get!(c)),
            0xaa => xor!(get!(d)),
            0xab => xor!(get!(e)),
            0xac => xor!(get!(h)),
            0xad => xor!(get!(l)),
            0xae => {
                let value = read!(hl);
                xor!(value);
            }
            0xaf => xor!(a),
            0xee => {
                let value = fetch!();
                xor!(value);
            }
            0xb0 => or!(get!(b)),
            0xb1 => or!(get!(c)),
            0xb2 => or!(get!(d)),
            0xb3 => or!(get!(e)),
            0xb4 => or!(get!(h)),
            0xb5 => or!(get!(l)),
            0xb6 => {
                let value = read!(hl);
                or!(value);
            }
            0xb7 => or!(a),
            0xf6 => {
                let value = fetch!();
                or!(value);
            }
            0xb8 => cp!(get!(b)),
            0xb9 => cp!(get!(c)),
            0xba => cp!(get!(d)),
            0xbb => cp!(get!(e)),
            0xbc => cp!(get!(h)),
            0xbd => cp!(get!(l)),
            0xbe => {
                let value = read!(hl);
                cp!(value);
            }
            0xbf => cp!(a),
            0xfe => {
                let value = fetch!();
                cp!(value);
            }
            0x04 => inc!(b),
            0x05 => dec!(b),
            0x06 => set!(b, fetch!()),
            0x0c => inc!(c),
            0x0d => dec!(c),
            0x0e => set!(c, fetch!()),
            0x14 => inc!(d),
            0x15 => dec!(d),
            0x16 => set!(d, fetch!()),
            0x1c => inc!(e),
            0x1d => dec!(e),
            0x1e => set!(e, fetch!()),
            0x24 => inc!(h),
            0x25 => dec!(h),
            0x26 => set!(h, fetch!()),
            0x2c => inc!(l),
            0x2d => dec!(l),
            0x2e => set!(l, fetch!()),
            0x34 => {
                let value = read!(hl);
                flags = flags.increment(value);
                write!(hl, flags.result);
            }
            0x35 => {
                let value = read!(hl);
                flags = flags.decrement(value);
                write!(hl, flags.result);
            }
            0x36 => {
                let value = fetch!();
                write!(hl, value);
            }
            0x3c => inc!(a),
            0x3d => dec!(a),
            0x3e => a = fetch!(),
            0x01 => {
                set!(c, fetch!());
                set!(b, fetch!());
            }
            0x03 => {
                bc = bc.wrapping_add(1);
                clock += cycle;
            }
            0x0b => {
                bc = bc.wrapping_sub(1);
                clock += cycle;
            }
            0x09 => {
                (flags, hl) = flags.add_words(hl, bc);
                clock += cycle;
            }
            0xc1 => {
                set!(c, pop!());
                set!(b, pop!());
            }
            0xc5 => {
                clock += cycle;
                push!(get!(b));
                push!(get!(c));
            }
            0x11 => {
                set!(e, fetch!());
                set!(d, fetch!());
            }
            0x13 => {
                de = de.wrapping_add(1);
                clock += cycle;
            }
            0x1b => {
                de = de.wrapping_sub(1);
                clock += cycle;
            }
            0x19 => {
                (flags, hl) = flags.add_words(hl, de);
                clock += cycle;
            }
            0xd1 => {
                set!(e, pop!());
                set!(d, pop!());
            }
            0xd5 => {
                clock += cycle;
                push!(get!(d));
                push!(get!(e));
            }
            0x21 => {
                set!(l, fetch!());
                set!(h, fetch!());
            }
            0x23 => {
                hl = hl.wrapping_add(1);
                clock += cycle;
            }
            0x2b => {
                hl = hl.wrapping_sub(1);
                clock += cycle;
            }
            0x29 => {
                (flags, hl) = flags.add_words(hl, hl);
                clock += cycle;
            }
            0xe1 => {
                set!(l, pop!());
                set!(h, pop!());
            }
            0xe5 => {
                clock += cycle;
                push!(get!(h));
                push!(get!(l));
            }
            0x31 => sp = fetch_word!(),
            0x33 => {
                sp = sp.wrapping_add(1);
                clock += cycle;
            }
            0x3b => {
                sp = sp.wrapping_sub(1);
                clock += cycle;
            }
            0x39 => {
                (flags, hl) = flags.add_words(hl, sp);
                clock += cycle;
            }
            0x20 => jump_relative!(!flags.is_zero()),
            0xc2 => jump!(!flags.is_zero()),
            0xc4 => call!(!flags.is_zero()),
            0xc0 => {
                clock += cycle;
                if !flags.is_zero() {
                    ret!();
                }
            }
            0x28 => jump_relative!(flags.is_zero()),
            0xca => jump!(flags.is_zero()),
            0xcc => call!(flags.is_zero()),
            0xc8 => {
                clock += cycle;
                if flags.is_zero() {
                    ret!();
                }
            }
            0x30 => jump_relative!(flags.carry == 0),
            0xd2 => jump!(flags.carry == 0),
            0xd4 => call!(flags.carry == 0),
            0xd0 => {
                clock += cycle;
                if flags.carry == 0 {
                    ret!();
                }
            }
            0x38 => jump_relative!(flags.carry != 0),
            0xda => jump!(flags.carry != 0),
            0xdc => call!(flags.carry != 0),
            0xd8 => {
                clock += cycle;
                if flags.carry != 0 {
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
            0x02 => write!(bc, a),
            0x12 => write!(de, a),
            0x0a => a = read!(bc),
            0x1a => a = read!(de),
            0x22 => {
                let address = hl;
                hl = address.wrapping_add(1);
                write!(address, a);
            }
            0x32 => {
                let address = hl;
                hl = address.wrapping_sub(1);
                write!(address, a);
            }
            0x2a => {
                let address = hl;
                hl = address.wrapping_add(1);
                a = read!(address);
            }
            0x3a => {
                let address = hl;
                hl = address.wrapping_sub(1);
                a = read!(address);
            }
            0x08 => {
                let address = fetch_word!();
                let [low, high] = sp.to_le_bytes();
                write!(address, low);
                write!(address.wrapping_add(1), high);
            }
            0x07 => (flags, a) = Flags::rotate_a(a, a >> 7, 0),
            0x17 => (flags, a) = Flags::rotate_a(a, flags.carry, 0),
            0x0f => (flags, a) = Flags::rotate_a(a, a & 1, 1),
            0x1f => (flags, a) = Flags::rotate_a(a, flags.carry, 1),
            0x27 => {
                flags = flags.decimal_adjust(a);
                a = flags.result;
            }
            0x2f => {
                a = !a;
                flags = flags.complemented();
            }
            0x37 => flags = flags.with_carry(1),
            0x3f => flags = flags.with_carry(flags.carry ^ 1),
            0x18 => jump_relative!(true),
            0xc3 => jump!(true),
            0xe9 => pc = hl,
            0xcd => call!(true),
            0xc9 => ret!(),
            0xd9 => {
                ret!();
                bus.ime = true;
                bus.reschedule();
            }
            0xe0 => {
                let address = 0xFF00 | u16::from(fetch!());
                write!(address, a);
            }
            0xf0 => {
                let address = 0xFF00 | u16::from(fetch!());
                a = read!(address);
            }
            0xe2 => write!(0xFF00 | u16::from(get!(c)), a),
            0xf2 => a = read!(0xFF00 | u16::from(get!(c))),
            0xea => {
                let address = fetch_word!();
                write!(address, a);
            }
            0xfa => {
                let address = fetch_word!();
                a = read!(address);
            }
            0xf1 => {
                flags = Flags::from_byte(pop!());
                a = pop!();
            }
            0xf5 => {
                clock += cycle;
                push!(a);
                push!(flags.to_byte());
            }
            0xe8 => {
                let offset = fetch!();
                (flags, sp) = Flags::add_to_sp(sp, offset);
                clock += 2 * cycle;
            }
            0xf8 => {
                let offset = fetch!();
                (flags, hl) = Flags::add_to_sp(sp, offset);
                clock += cycle;
            }
            0xf9 => {
                sp = hl;
                clock += cycle;
            }
            0xcb => {
                let opcode = fetch!();
                let memory = opcode & 7 == 6;
                let value = if memory {
                    read!(hl)
                } else {
                    registers!().get(opcode)
                };
                let result;
                (flags, result) = flags.prefixed(opcode, value);
                // BIT only looks.
                if opcode & 0xC0 != 0x40 {
                    if memory {
                        write!(hl, result);
                    } else {
                        match opcode & 7 {
                            0 => set!(b, result),
                            1 => set!(c, result),
                            2 => set!(d, result),
                            3 => set!(e, result),
                            4 => set!(h, result),
                            5 => set!(l, result),
                            _ => a = result,
                        }
                    }
                }
            }
            0xf3 => {
                bus.ime = false;
                bus.enabling = false;
                bus.reschedule();
            }
            0xfb => {
                if !bus.ime && !bus.enabling {
                    break Stop::EnableInterrupts;
                }
            }
            0x76 => {
                break Stop::Halt;
            }
            0x10 => {
                pc = pc.wrapping_add(1);
                break Stop::Sleep;
            }
            0xd3 | 0xdb | 0xdd | 0xe3 | 0xe4 | 0xeb | 0xec | 0xed | 0xf4 | 0xfc | 0xfd => {
                break Stop::Hang;
            }
        }
        if clock >= bus.next_event {
            break Stop::Event;
        }
        opcode = fetch!();
    };
    *registers = registers!();
    bus.clock = clock;
    stop
}
