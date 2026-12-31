//! The way into translated code, on processors that run it from memory. With `calls` and the
//! bridge to a page, the only place of this core with unsafe code.
#![allow(unsafe_code)]

use std::ops::{Deref, DerefMut};

use nostyra_jit_kit::memory;

use super::machine::{self, Unit};
use super::translate::{Entry, Mode, PART};
use crate::console::Console;
use crate::cpu::Cpu;

pub const UNIT: usize = size_of::<Unit>();

/// Memory with translated code.
pub struct CodeMemory(memory::CodeMemory<Unit>);

impl Deref for CodeMemory {
    type Target = memory::CodeMemory<Unit>;

    fn deref(&self) -> &memory::CodeMemory<Unit> {
        &self.0
    }
}

impl DerefMut for CodeMemory {
    fn deref_mut(&mut self) -> &mut memory::CodeMemory<Unit> {
        &mut self.0
    }
}

/// How translated code is entered, with the calling convention `$abi`.
macro_rules! entry {
    ($abi:literal) => {
        type Enter = unsafe extern $abi fn(
            *mut Cpu,
            *mut u8,
            *mut u8,
            *const Entry,
            *const Unit,
            *const Unit,
            *mut Console,
        ) -> u64;
    };
}
#[cfg(target_arch = "x86_64")]
entry!("sysv64");
#[cfg(not(target_arch = "x86_64"))]
entry!("C");

impl CodeMemory {
    /// `None` where the system does not allow it.
    pub fn new(units: usize) -> Option<Self> {
        memory::CodeMemory::new(units).map(Self)
    }

    /// Runs translated code from `at` until it comes back; tells why.
    pub fn enter(&self, enter: usize, at: usize, console: &mut Console, table: &[Entry]) -> u32 {
        let mode = Mode::of(console.cpu.fpscr);
        console.cpu.rounding = machine::rounding(console.cpu.fpscr);
        let part = &table[mode.number() * PART / size_of::<Entry>()..];
        let (start, enter, goal) = (self.address(0), self.address(enter), self.address(at));
        let console: *mut Console = console;
        // SAFETY: `enter` is the code that `stubs` wrote for this very signature. It uses the
        // pointers inside the blocks they come from: places in main memory and in its marks
        // are cut to their size, and the table has a part for each mode. It calls the function
        // of `calls` only with the `console` given here, while no other reference to it is in
        // use.
        unsafe {
            let run: Enter = std::mem::transmute(enter);
            let cpu = &raw mut (*console).cpu;
            let ram = (&raw mut *(*console).memory.ram).cast();
            let marks = (&raw mut *(*console).memory.marks).cast();
            run(cpu, ram, marks, part.as_ptr(), start, goal, console) as u32
        }
    }
}
