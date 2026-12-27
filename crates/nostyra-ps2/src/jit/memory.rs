//! Memory that holds and runs translated code, on processors that run it from memory. With
//! the files beside it for each system, `calls` and the bridge to a page, the only place
//! of this core with unsafe code.
#![allow(unsafe_code)]

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use super::calls::UnitCall;
use super::machine::Unit;
use crate::console::Console;
use crate::ee::cpu::Cpu;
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

/// How translated code is entered, with the calling convention `$abi`.
macro_rules! entries {
    ($abi:literal) => {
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
    };
}

#[cfg(target_arch = "x86_64")]
entries!("sysv64");
#[cfg(not(target_arch = "x86_64"))]
entries!("C");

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
