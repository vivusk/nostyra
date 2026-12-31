//! The way into translated code, on processors that run it from memory. With `calls` and the
//! bridge to a page, the only place of this core with unsafe code.
#![allow(unsafe_code)]

use std::ops::{Deref, DerefMut};

use nostyra_jit_kit::memory;

use super::calls::UnitCall;
use super::machine::Unit;
use crate::console::Console;
use crate::ee::cpu::Cpu;
use crate::vu::{Registers, Vu};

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

impl CodeMemory {
    /// `None` where the system does not allow it.
    pub fn new(units: usize) -> Option<Self> {
        memory::CodeMemory::new(units).map(Self)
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
    /// Addresses: of all the code, of the way in and of the goal.
    fn places(&self, entry: usize, at: usize) -> (*const Unit, *const Unit, *const Unit) {
        (self.address(0), self.address(entry), self.address(at))
    }

    /// Runs translated code from `at` until it comes back; tells why.
    pub fn enter(&self, entry: usize, at: usize, console: &mut Console, table: &[u32]) -> u64 {
        let (start, entry, goal) = self.places(entry, at);
        let console: *mut Console = console;
        // SAFETY: `entry` is the code that `stubs` wrote for this very signature. It uses
        // the pointers inside the blocks they come from, and calls the functions above
        // only with the `console` given here, while no other reference to it is in use.
        unsafe {
            let run: Entry = std::mem::transmute(entry);
            let cpu = &raw mut (*console).cpu;
            let ram = (*console).memory.as_mut_ptr();
            let unit = &raw mut (*console).vu0.reg;
            run(cpu, ram, unit, table.as_ptr(), start, goal, console)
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
        let (start, entry, goal) = self.places(entry, at);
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
            let run: UnitEntry = std::mem::transmute(entry);
            let registers = &raw mut (*vu).reg;
            let data = (*vu).data.as_mut_ptr();
            run(
                registers,
                data,
                state.as_mut_ptr(),
                start,
                goal,
                &raw mut call,
            )
        }
    }
}
