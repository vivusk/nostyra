//! The way between Rust, the page and translated code. With `memory` of the other
//! machines, the only place of this core with unsafe code.
#![allow(unsafe_code)]

use std::mem::offset_of;

use crate::console::Console;
use crate::cpu::Cpu;

#[link(wasm_import_module = "jit")]
unsafe extern "C" {
    /// Makes a table for translated code that begins with this module's functions. Gives
    /// the number of its `enter` in the core's own table, or 0.
    fn open(module: *const u8, bytes: usize) -> usize;
    /// Adds a module, whose functions go into the table before place `end`.
    fn add(table: usize, module: *const u8, bytes: usize, end: u32) -> bool;
    /// Takes functions out of the table.
    fn forget(table: usize, from: u32, end: u32);
    fn close(table: usize);
}

type Entry = unsafe extern "C" fn(*mut Cpu, i32, u32) -> u32;
type Call = unsafe extern "C" fn(*mut Cpu, u32, u64) -> u64;

/// Translated code and its table, both outside of this core's memory.
pub struct Code {
    table: usize,
}

impl Code {
    pub fn new(stubs: &[u8]) -> Option<Self> {
        // SAFETY: the page only reads the bytes.
        let table = unsafe { open(stubs.as_ptr(), stubs.len()) };
        (table != 0).then_some(Self { table })
    }

    pub fn add(&mut self, module: &[u8], end: u32) -> bool {
        // SAFETY: the page only reads the bytes.
        unsafe { add(self.table, module.as_ptr(), module.len(), end) }
    }

    pub fn forget(&mut self, from: u32, end: u32) {
        // SAFETY: a number that is not there is ignored.
        unsafe { forget(self.table, from, end) }
    }

    /// Runs block `number` and what follows, until it comes back. Tells why.
    pub fn enter(&self, number: u32, console: &mut Console) -> u32 {
        let console: *mut Console = console;
        // SAFETY: `open` gave the number of a function with this very signature. The code
        // behind it uses the console's state, memory and table of blocks inside their
        // bounds, and calls the functions below only with the pointer given here, while no
        // other reference to the console is in use.
        unsafe {
            let enter: Entry = std::mem::transmute(self.table);
            let slice = (*console).cpu.slice;
            enter(&raw mut (*console).cpu, slice, number)
        }
    }
}

impl Drop for Code {
    fn drop(&mut self) {
        // SAFETY: nothing runs this code any more.
        unsafe { close(self.table) }
    }
}

/// The console that a processor's state is part of.
///
/// # Safety
/// `cpu` comes from `Code::enter`, and that call is not over.
unsafe fn console<'a>(cpu: *mut Cpu) -> &'a mut Console {
    // SAFETY: `enter` made the pointer from one to the whole console.
    unsafe { &mut *cpu.byte_sub(offset_of!(Console, cpu)).cast() }
}

macro_rules! accesses {
    ($($read:ident $write:ident $type:ty;)*) => {
        $(
            unsafe extern "C" fn $read(cpu: *mut Cpu, at: u32, _: u64) -> u64 {
                // SAFETY: only translated code calls this.
                u64::from(unsafe { console(cpu) }.$read(at))
            }
            unsafe extern "C" fn $write(cpu: *mut Cpu, at: u32, value: u64) -> u64 {
                // SAFETY: only translated code calls this.
                unsafe { console(cpu) }.$write(at, value as $type);
                0
            }
        )*
    };
}

accesses! {
    read8 write8 u8;
    read16 write16 u16;
    read32 write32 u32;
    read64 write64 u64;
}

unsafe extern "C" fn execute(cpu: *mut Cpu, code: u32, _: u64) -> u64 {
    // SAFETY: only translated code calls this.
    unsafe { console(cpu) }.execute(code);
    0
}

/// Numbers of the functions that translated code calls.
pub struct Calls {
    pub reads: [u32; 4],
    pub writes: [u32; 4],
    pub execute: u32,
}

pub fn calls() -> Calls {
    let number = |call: Call| call as usize as u32;
    Calls {
        reads: [read8, read16, read32, read64].map(|call| number(call as Call)),
        writes: [write8, write16, write32, write64].map(|call| number(call as Call)),
        execute: number(execute),
    }
}
