//! Memory that holds and runs translated code, and the calls between that and Rust. With
//! the files beside it for each system, the only place of this core with unsafe code.
#![allow(unsafe_code)]

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use super::machine::Unit;
use super::UNIT;
use crate::console::Console;
use crate::cpu::Cpu;
use crate::model::{Model, MORE_BYTES};
#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;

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

/// Whether an access has to come here: translated code does those to the Wii's second memory
/// by itself.
fn is_slow(console: &Console, at: u32, bytes: usize) -> bool {
    let is_there = matches!(at >> 26, 0x24 | 0x34);
    let is_whole = (at & 0x03FF_FFFF) as usize <= MORE_BYTES - bytes;
    console.hw.model == Model::GameCube || !is_there || !is_whole
}

/// Everything that crosses between Rust and translated code, with the calling convention
/// `$abi`. Values cross as they lie in the console's memory, first byte lowest.
macro_rules! crossing {
    ($abi:literal; $($read:ident $write:ident $from:ident $to:ident $type:ty;)*) => {
        type Entry = unsafe extern $abi fn(
            *mut Cpu,
            *mut u8,
            *const u32,
            *const Unit,
            *const Unit,
            *mut Console,
            *mut u8,
        ) -> u64;
        type Call = unsafe extern $abi fn(*mut Console, u32, u64) -> u64;
        $(
            unsafe extern $abi fn $read(console: *mut Console, at: u32, _: u64) -> u64 {
                // SAFETY: see `enter`.
                let console = unsafe { &mut *console };
                debug_assert!(is_slow(console, at, size_of::<$type>()), "{at:#X}");
                u64::from(console.$from(at).swap_bytes())
            }
            unsafe extern $abi fn $write(console: *mut Console, at: u32, value: u64) -> u64 {
                // SAFETY: see `enter`.
                let console = unsafe { &mut *console };
                debug_assert!(is_slow(console, at, size_of::<$type>()), "{at:#X}");
                console.$to(at, (value as $type).swap_bytes());
                0
            }
        )*
        unsafe extern $abi fn burst(console: *mut Console, _: u32, _: u64) -> u64 {
            // SAFETY: see `enter`.
            unsafe { &mut *console }.burst();
            0
        }
        unsafe extern $abi fn execute(console: *mut Console, code: u32, _: u64) -> u64 {
            // SAFETY: see `enter`.
            unsafe { &mut *console }.execute(code);
            0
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

impl CodeMemory {
    /// Runs translated code from `at` until it comes back; tells why, see `WAITS` and
    /// `STALE`.
    pub fn enter(&self, entry: usize, at: usize, console: &mut Console, table: &[u32]) -> u64 {
        assert!(entry < self.units && at < self.units);
        let console: *mut Console = console;
        // SAFETY: `entry` is the code that `stubs` wrote for this very signature. It uses
        // the pointers inside the blocks they come from, and calls the functions above
        // only with the `console` given here, while no other reference to it is in use.
        unsafe {
            let run: Entry = std::mem::transmute(self.start.add(entry));
            let cpu = &raw mut (*console).cpu;
            let ram = (*console).ram.as_mut_ptr();
            let cache = (*console).cache.as_mut_ptr();
            let goal = self.start.add(at);
            run(cpu, ram, table.as_ptr(), self.start, goal, console, cache)
        }
    }
}

/// Addresses of the functions that translated code calls.
pub struct Calls {
    pub reads: [u64; 4],
    pub writes: [u64; 4],
    pub burst: u64,
    pub execute: u64,
}

pub fn calls() -> Calls {
    let address = |call: Call| call as usize as u64;
    Calls {
        reads: [slow_read8, slow_read16, slow_read32, slow_read64].map(|c| address(c as Call)),
        writes: [slow_write8, slow_write16, slow_write32, slow_write64].map(|c| address(c as Call)),
        burst: address(burst),
        execute: address(execute),
    }
}
