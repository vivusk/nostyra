//! Memory that holds and runs translated code, and the calls between that and Rust. With
//! the files beside it for each system, the only place of this core with unsafe code.
#![allow(unsafe_code)]

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use super::machine::Unit;
use crate::console::Console;
use crate::ee::cpu::{Cpu, Quad};
use crate::vu::{Registers, Vu};
#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;

pub const UNIT: usize = size_of::<Unit>();

/// A stretch of memory that may be written and executed.
pub struct CodeMemory {
    start: *mut Unit,
    units: usize,
}

// SAFETY: the memory belongs to this value alone.
unsafe impl Send for CodeMemory {}

impl CodeMemory {
    /// `None` where the system does not allow it.
    pub fn new(units: usize) -> Option<Self> {
        system::reserve(units * UNIT).map(|start| Self {
            start: start.cast(),
            units,
        })
    }

    pub fn units(&self) -> usize {
        self.units
    }

    /// Puts code at `at` and makes the processor see it.
    pub fn write(&mut self, at: usize, code: &[Unit]) {
        assert!(at + code.len() <= self.units);
        // SAFETY: the range is inside the memory of `new`; nothing runs this memory
        // meanwhile, as the thread that owns it is here.
        unsafe {
            let to = self.start.add(at).cast();
            system::write(to, code.as_ptr().cast(), code.len() * UNIT);
        }
    }
}

impl Drop for CodeMemory {
    fn drop(&mut self) {
        // SAFETY: the memory of `new`, which nothing uses any more.
        unsafe { system::release(self.start.cast(), self.units * UNIT) };
    }
}

/// Everything that crosses between Rust and translated code, with the calling convention
/// `$abi`. Values cross as numbers, vectors through memory.
macro_rules! crossing {
    ($abi:literal; $($read:ident $write:ident $from:ident $to:ident $type:ty;)*) => {
        type Entry = unsafe extern $abi fn(
            *mut Cpu,
            *mut u8,
            *mut Registers,
            *const u32,
            *const Unit,
            *const Unit,
            *mut Console,
        ) -> u64;
        type UnitEntry = unsafe extern $abi fn(
            *mut Registers,
            *mut u8,
            *mut u32,
            *const Unit,
            *const Unit,
            *mut UnitCall<'_>,
        ) -> u64;
        type Call = unsafe extern $abi fn(*mut Console, u32, u64) -> u64;
        type CallOfUnit = unsafe extern $abi fn(*mut UnitCall<'_>, u32, u32) -> u64;
        $(
            unsafe extern $abi fn $read(console: *mut Console, at: u32, _: u64) -> u64 {
                // SAFETY: see `enter`.
                u64::from(unsafe { &mut *console }.$from(at))
            }
            unsafe extern $abi fn $write(console: *mut Console, at: u32, value: u64) -> u64 {
                // SAFETY: see `enter`.
                unsafe { &mut *console }.$to(at, value as $type);
                0
            }
        )*
        unsafe extern $abi fn slow_read128(console: *mut Console, at: u32, to: u64) -> u64 {
            // SAFETY: see `enter`; `to` is a place for a vector in the code's own frame.
            unsafe { *(to as *mut Quad) = (*console).read128(at & !15) };
            0
        }
        unsafe extern $abi fn slow_write128(console: *mut Console, at: u32, from: u64) -> u64 {
            // SAFETY: as above.
            unsafe { (*console).write128(at & !15, *(from as *const Quad)) };
            0
        }
        unsafe extern $abi fn execute(console: *mut Console, code: u32, _: u64) -> u64 {
            // SAFETY: see `enter`.
            unsafe { &mut *console }.execute(code);
            0
        }
        unsafe extern $abi fn kick(call: *mut UnitCall<'_>, at: u32, _: u32) -> u64 {
            // SAFETY: see `run_unit`.
            let call = unsafe { &mut *call };
            (call.kick)(call.vu, at);
            0
        }
        unsafe extern $abi fn function(call: *mut UnitCall<'_>, code: u32, _: u32) -> u64 {
            use crate::vu::{elementary::elementary, pair::Word};
            // SAFETY: see `run_unit`.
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
    vu: *mut Vu,
    kick: &'a mut dyn FnMut(*mut Vu, u32),
}

impl CodeMemory {
    /// Runs translated code from `at` until it comes back; tells why.
    pub fn enter(&self, entry: usize, at: usize, console: &mut Console, table: &[u32]) -> u64 {
        assert!(entry < self.units && at < self.units);
        let console: *mut Console = console;
        // SAFETY: `entry` is the code that `stubs` wrote for this very signature. It uses
        // the pointers inside the blocks they come from, and calls the functions above
        // only with the `console` given here, while no other reference to it is in use.
        unsafe {
            let run: Entry = std::mem::transmute(self.start.add(entry));
            let cpu = &raw mut (*console).cpu;
            let ram = (*console).memory.as_mut_ptr();
            let unit = &raw mut (*console).vu0.reg;
            let goal = self.start.add(at);
            run(cpu, ram, unit, table.as_ptr(), self.start, goal, console)
        }
    }

    /// Runs a translated program of a vector unit. `state` is the memory of its
    /// pipelines, as large as the code expects.
    pub fn run_unit(
        &self,
        entry: usize,
        at: usize,
        vu: &mut Vu,
        state: &mut [u32; super::units::STATE],
        kick: &mut dyn FnMut(&mut Vu, u32),
    ) -> u64 {
        assert!(entry < self.units && at < self.units);
        let vu: *mut Vu = vu;
        // SAFETY: the pointer is the one of `call`, and the code uses it only outside.
        let mut kick = |vu: *mut Vu, at: u32| kick(unsafe { &mut *vu }, at);
        let mut call = UnitCall {
            vu,
            kick: &mut kick,
        };
        // SAFETY: as in `enter`: the entry is written for this signature, distances into
        // the unit's memory are held inside by the code, and no other reference to the
        // unit is in use while it runs.
        unsafe {
            let run: UnitEntry = std::mem::transmute(self.start.add(entry));
            let registers = &raw mut (*vu).reg;
            let data = (*vu).data.as_mut_ptr();
            run(
                registers,
                data,
                state.as_mut_ptr(),
                self.start,
                self.start.add(at),
                &raw mut call,
            )
        }
    }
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
