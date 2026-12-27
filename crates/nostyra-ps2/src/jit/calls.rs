//! The functions of Rust that translated code calls.
#![allow(unsafe_code)]

use crate::console::Console;
use crate::ee::cpu::Quad;
use crate::vu::Vu;

/// Everything that crosses between Rust and translated code, with the calling convention
/// `$abi`. Values cross as numbers, vectors through memory.
macro_rules! crossing {
    ($abi:literal; $($read:ident $write:ident $from:ident $to:ident $type:ty;)*) => {
        type Call = unsafe extern $abi fn(*mut Console, u32, u64) -> u64;
        type CallOfUnit = unsafe extern $abi fn(*mut UnitCall<'_>, u32, u64) -> u64;
        $(
            unsafe extern $abi fn $read(console: *mut Console, at: u32, _: u64) -> u64 {
                // SAFETY: see `CodeMemory::enter` and `Code::enter`.
                u64::from(unsafe { &mut *console }.$from(at))
            }
            unsafe extern $abi fn $write(console: *mut Console, at: u32, value: u64) -> u64 {
                // SAFETY: see `CodeMemory::enter` and `Code::enter`.
                unsafe { &mut *console }.$to(at, value as $type);
                0
            }
        )*
        unsafe extern $abi fn slow_read128(console: *mut Console, at: u32, to: u64) -> u64 {
            // SAFETY: as above; `to` is a place for a vector that belongs to translated code.
            unsafe { *(to as *mut Quad) = (*console).read128(at & !15) };
            0
        }
        unsafe extern $abi fn slow_write128(console: *mut Console, at: u32, from: u64) -> u64 {
            // SAFETY: as above.
            unsafe { (*console).write128(at & !15, *(from as *const Quad)) };
            0
        }
        unsafe extern $abi fn execute(console: *mut Console, code: u32, _: u64) -> u64 {
            // SAFETY: see `CodeMemory::enter` and `Code::enter`.
            unsafe { &mut *console }.execute(code);
            0
        }
        unsafe extern $abi fn kick(call: *mut UnitCall<'_>, at: u32, _: u64) -> u64 {
            // SAFETY: see `run_unit` beside them.
            let call = unsafe { &mut *call };
            (call.kick)(call.vu, at);
            0
        }
        unsafe extern $abi fn function(call: *mut UnitCall<'_>, code: u32, _: u64) -> u64 {
            use crate::vu::{elementary::elementary, pair::Word};
            // SAFETY: see `run_unit` beside them.
            let vu = unsafe { &mut *(*call).vu };
            let op = Word(code);
            u64::from(elementary(op, &vu.reg.vf[op.fs()]))
        }
    };
}

/// One convention for x86-64 on every system. The compiler does what Windows wants
/// otherwise, on both sides of a call.
#[cfg(target_arch = "x86_64")]
macro_rules! with_convention {
    ($($rest:tt)*) => { crossing! { "sysv64"; $($rest)* } };
}
#[cfg(not(target_arch = "x86_64"))]
macro_rules! with_convention {
    ($($rest:tt)*) => { crossing! { "C"; $($rest)* } };
}

with_convention! {
    slow_read8 slow_write8 read8 write8 u8;
    slow_read16 slow_write16 read16 write16 u16;
    slow_read32 slow_write32 read32 write32 u32;
    slow_read64 slow_write64 read64 write64 u64;
}

/// What a program of a vector unit calls Rust with.
pub struct UnitCall<'a> {
    pub vu: *mut Vu,
    pub kick: &'a mut dyn FnMut(*mut Vu, u32),
}

/// Addresses of the functions that translated code calls.
pub struct Calls {
    pub reads: [u64; 5],
    pub writes: [u64; 5],
    pub execute: u64,
    pub kick: u64,
    pub function: u64,
}

pub fn calls() -> Calls {
    let address = |call: Call| call as usize as u64;
    let of_unit = |call: CallOfUnit| call as usize as u64;
    Calls {
        reads: [
            slow_read8,
            slow_read16,
            slow_read32,
            slow_read64,
            slow_read128,
        ]
        .map(|c| address(c as Call)),
        writes: [
            slow_write8,
            slow_write16,
            slow_write32,
            slow_write64,
            slow_write128,
        ]
        .map(|c| address(c as Call)),
        execute: address(execute),
        kick: of_unit(kick),
        function: of_unit(function),
    }
}
