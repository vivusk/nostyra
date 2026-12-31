//! Loads and stores of kept blocks. Nearly all of them go to main memory, and those are done
//! here. Everything else is left to the interpreter.

use super::flow::{Flow, Work};
use super::steps::Step;
use super::windows::PIECE_BITS;
use crate::bus::{CACHE_BYTES, LOCKED};
use crate::console::Console;
use crate::cpu::msr;
use crate::float::store_single;
use crate::interp::Op;
use crate::paired::{inverse_scale, scale};

/// Memories that a load or store may mean.
const MAIN: u8 = 0;
/// The half of the data cache that a program may lock and use as memory.
const CACHE: u8 = 1;
/// The gather pipe, into which a program writes what it wants drawn.
const PIPE: u8 = 2;

/// Where the pipe is, for programs that have the console's map of memory.
const PIPE_AT: u32 = 0xCC00_8000;

/// Bytes of the memory `FROM` at an address.
macro_rules! bytes {
    ($console:ident, $at:expr, $bytes:expr, $get:ident) => {{
        let at = $at;
        if FROM == CACHE {
            let place = at as usize & (CACHE_BYTES - 1);
            $console.cache.$get(place..place + $bytes)
        } else {
            let place = $console.windows.place(at);
            $console.ram.$get(place..place + $bytes)
        }
    }};
}

/// `KIND` is the primary opcode without the bit that moves the address on.
#[inline(always)]
fn one<const KIND: u32, const FROM: u8>(console: &mut Console, d: usize, at: u32) -> Option<()> {
    macro_rules! load {
        ($type:ty, $bytes:literal) => {{
            if FROM == PIPE {
                return None;
            }
            let bytes = bytes!(console, at, $bytes, get)?;
            <$type>::from_be_bytes(bytes.try_into().ok()?)
        }};
    }
    macro_rules! store {
        ($value:expr, $bytes:literal) => {{
            let value = $value;
            if FROM == PIPE {
                console.gather(value.into(), $bytes);
            } else {
                bytes!(console, at, $bytes, get_mut)?.copy_from_slice(&value.to_be_bytes());
            }
        }};
    }
    match KIND {
        32 => console.cpu.gpr[d] = load!(u32, 4),
        34 => console.cpu.gpr[d] = u32::from(load!(u8, 1)),
        36 => store!(console.cpu.gpr[d], 4),
        38 => store!(console.cpu.gpr[d] as u8, 1),
        40 => console.cpu.gpr[d] = u32::from(load!(u16, 2)),
        42 => console.cpu.gpr[d] = load!(i16, 2) as i32 as u32,
        44 => store!(console.cpu.gpr[d] as u16, 2),
        48 => console.cpu.ps[d] = [f64::from(f32::from_bits(load!(u32, 4))); 2],
        50 => console.cpu.ps[d][0] = f64::from_bits(load!(u64, 8)),
        52 => store!(store_single(console.cpu.ps[d][0]), 4),
        _ => store!(console.cpu.ps[d][0].to_bits(), 8),
    }
    Some(())
}

/// The memory that an address outside of main memory means, if it is the locked cache or
/// the pipe. The commands of the pipe may end the slice.
fn other_memory(console: &mut Console, at: u32) -> Option<u8> {
    if at >> 28 == LOCKED {
        Some(CACHE)
    } else if at & !31 == PIPE_AT && console.cpu.msr & msr::DR != 0 {
        console.catch_up();
        Some(PIPE)
    } else {
        None
    }
}

/// A load or store of one register that is not number 0 for its address. `CODE` is the
/// primary opcode; with `INDEXED` a register stands in for the displacement.
pub struct Access<const CODE: u32, const INDEXED: bool>;

/// `one`, with the kind made of the opcode.
#[inline(always)]
fn of_code<const CODE: u32, const FROM: u8>(c: &mut Console, d: usize, at: u32) -> Option<()> {
    macro_rules! kinds {
        ($($kind:literal)*) => {
            match CODE & !1 {
                $($kind => one::<$kind, FROM>(c, d, at),)*
                _ => None,
            }
        };
    }
    kinds!(32 34 36 38 40 42 44 48 50 52 54)
}

impl<const CODE: u32, const INDEXED: bool> Access<CODE, INDEXED> {
    #[inline(always)]
    fn address(console: &Console, op: &Op) -> u32 {
        let gpr = &console.cpu.gpr;
        let more = if INDEXED { gpr[op.b()] } else { op.simm() };
        gpr[op.a()].wrapping_add(more)
    }

    #[inline(always)]
    fn go<const FROM: u8>(console: &mut Console, op: &Op, at: u32) -> Flow {
        if of_code::<CODE, FROM>(console, op.d(), at).is_none() {
            return Flow::Far;
        }
        if CODE & 1 != 0 {
            console.cpu.gpr[op.a()] = at;
        }
        Flow::Next
    }
}

impl<const CODE: u32, const INDEXED: bool> Work for Access<CODE, INDEXED> {
    #[inline(always)]
    fn act(console: &mut Console, step: &Step) -> Flow {
        let op = Op(step.code);
        let at = Self::address(console, &op);
        Self::go::<MAIN>(console, &op, at)
    }

    fn aside(console: &mut Console, step: &Step) -> Flow {
        let op = Op(step.code);
        let at = Self::address(console, &op);
        match other_memory(console, at) {
            Some(CACHE) => Self::go::<CACHE>(console, &op, at),
            Some(_) => Self::go::<PIPE>(console, &op, at),
            None => Flow::Far,
        }
    }
}

/// `psq_l` and, with `STORE`, `psq_st`, where the address has a register that is not 0.
pub struct Quantized<const STORE: bool>;

impl<const STORE: bool> Quantized<STORE> {
    #[inline(always)]
    fn address(console: &Console, op: &Op) -> u32 {
        let offset = ((op.0 << 20) as i32 >> 20) as u32;
        console.cpu.gpr[op.a()].wrapping_add(offset)
    }

    #[inline(always)]
    fn go<const FROM: u8>(console: &mut Console, op: &Op, at: u32) -> Flow {
        // Two numbers, the second of which could lie in another piece of memory.
        let apart = at.wrapping_add(7) ^ at >= 1 << PIECE_BITS;
        if apart || pair::<STORE, FROM>(console, op, at).is_none() {
            return Flow::Far;
        }
        Flow::Next
    }
}

impl<const STORE: bool> Work for Quantized<STORE> {
    #[inline(always)]
    fn act(console: &mut Console, step: &Step) -> Flow {
        let op = Op(step.code);
        let at = Self::address(console, &op);
        Self::go::<MAIN>(console, &op, at)
    }

    fn aside(console: &mut Console, step: &Step) -> Flow {
        let op = Op(step.code);
        let at = Self::address(console, &op);
        match other_memory(console, at) {
            Some(CACHE) => Self::go::<CACHE>(console, &op, at),
            // The second number must not lie behind the pipe.
            Some(_) if at & 31 <= 24 => Self::go::<PIPE>(console, &op, at),
            _ => Flow::Far,
        }
    }
}

#[inline(always)]
fn pair<const STORE: bool, const FROM: u8>(c: &mut Console, op: &Op, at: u32) -> Option<()> {
    let one = op.0 & 0x8000 != 0;
    let format = c.cpu.gqr[(op.0 >> 12 & 7) as usize];
    if STORE {
        store_pair::<FROM>(c, op.d(), at, one, format)
    } else if FROM == PIPE {
        None
    } else {
        load_pair::<FROM>(c, op.d(), at, one, format >> 16)
    }
}

/// As `Console::load_quantized`.
#[inline(always)]
fn load_pair<const FROM: u8>(
    console: &mut Console,
    d: usize,
    at: u32,
    one: bool,
    format: u32,
) -> Option<()> {
    macro_rules! pair {
        ($type:ty, $bytes:literal, $number:expr) => {{
            let number = $number;
            let bytes = bytes!(console, at, 2 * $bytes, get)?;
            let (first, second) = bytes.split_at_checked($bytes)?;
            let first = number(<$type>::from_be_bytes(first.try_into().ok()?));
            let second = number(<$type>::from_be_bytes(second.try_into().ok()?));
            [f64::from(first), if one { 1.0 } else { f64::from(second) }]
        }};
    }
    let scale = inverse_scale(format >> 8);
    console.cpu.ps[d] = match format & 7 {
        4 => pair!(u8, 1, |value| f32::from(value) * scale),
        5 => pair!(u16, 2, |value| f32::from(value) * scale),
        6 => pair!(i8, 1, |value| f32::from(value) * scale),
        7 => pair!(i16, 2, |value| f32::from(value) * scale),
        _ => pair!(u32, 4, f32::from_bits),
    };
    Some(())
}

/// As `Console::store_quantized`.
#[inline(always)]
fn store_pair<const FROM: u8>(
    console: &mut Console,
    s: usize,
    at: u32,
    one: bool,
    format: u32,
) -> Option<()> {
    let numbers = console.cpu.ps[s];
    macro_rules! pair {
        ($bytes:literal, $number:expr) => {{
            let number = $number;
            let (first, second) = (number(numbers[0]), number(numbers[1]));
            if FROM == PIPE {
                console.gather(first.into(), $bytes);
                if !one {
                    console.gather(second.into(), $bytes);
                }
            } else {
                let bytes = bytes!(console, at, 2 * $bytes, get_mut)?;
                let (one_place, other_place) = bytes.split_at_mut_checked($bytes)?;
                one_place.copy_from_slice(&first.to_be_bytes());
                if !one {
                    other_place.copy_from_slice(&second.to_be_bytes());
                }
            }
        }};
    }
    let scale = scale(format >> 8);
    match format & 7 {
        4 => pair!(1, |value| (value as f32 * scale) as u8),
        5 => pair!(2, |value| (value as f32 * scale) as u16),
        6 => pair!(1, |value| (value as f32 * scale) as i8 as u8),
        7 => pair!(2, |value| (value as f32 * scale) as i16 as u16),
        _ => pair!(4, store_single),
    }
    Some(())
}
