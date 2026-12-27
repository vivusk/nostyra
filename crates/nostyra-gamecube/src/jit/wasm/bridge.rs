//! The way between Rust, the page and translated code. With `memory` of the other
//! machines, the only place of this core with unsafe code.
#![allow(unsafe_code)]

use std::cell::Cell;
use std::mem::offset_of;

use crate::console::Console;
use crate::cpu::Cpu;
use crate::dsp::bus::Bus;
use crate::dsp::core::Core;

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

type Entry<T> = unsafe extern "C" fn(*mut T, i32, u32) -> u32;
type Call<T> = unsafe extern "C" fn(*mut T, u32, u64) -> u64;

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
            let enter: Entry<Cpu> = std::mem::transmute(self.table);
            let slice = (*console).cpu.slice;
            enter(&raw mut (*console).cpu, slice, number)
        }
    }

    /// The same for the sound processor, with the cycles that are left. Gives also how
    /// many are left then.
    pub fn enter_sound(
        &self,
        number: u32,
        left: i32,
        core: &mut Core,
        bus: &mut Bus,
    ) -> (u32, i32) {
        let core: *mut Core = core;
        BUS.set((&raw mut *bus).cast());
        // SAFETY: as in `enter`. The bus stays where it is for as long as this lasts, and
        // is only used through `BUS` meanwhile.
        unsafe {
            let enter: Entry<Core> = std::mem::transmute(self.table);
            let why = enter(core, left, number);
            BUS.set(std::ptr::null_mut());
            (why, (*core).left)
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
    let number = |call: Call<Cpu>| call as usize as u32;
    Calls {
        reads: [read8, read16, read32, read64].map(|call| number(call as Call<Cpu>)),
        writes: [write8, write16, write32, write64].map(|call| number(call as Call<Cpu>)),
        execute: number(execute),
    }
}

thread_local! {
    /// What the sound processor reaches, while its translated code runs.
    static BUS: Cell<*mut ()> = const { Cell::new(std::ptr::null_mut()) };
}

/// A bit above the word that comes back: the console has to look at things.
const STOP: u64 = 1 << 16;

fn stop(core: &Core) -> u64 {
    if core.pending != 0 || core.new_program {
        STOP
    } else {
        0
    }
}

unsafe extern "C" fn read_sound(core: *mut Core, at: u32, _: u64) -> u64 {
    // SAFETY: only translated code calls this, from inside of `enter_sound`.
    let (core, bus) = unsafe { (&mut *core, &mut *BUS.get().cast::<Bus>()) };
    u64::from(core.read(bus, at as u16)) | stop(core)
}

unsafe extern "C" fn write_sound(core: *mut Core, at: u32, value: u64) -> u64 {
    // SAFETY: only translated code calls this, from inside of `enter_sound`.
    let (core, bus) = unsafe { (&mut *core, &mut *BUS.get().cast::<Bus>()) };
    core.write(bus, at as u16, value as u16);
    stop(core)
}

/// Numbers of the functions that read and write for the sound processor.
pub fn sound_calls() -> (u32, u32) {
    let number = |call: Call<Core>| call as usize as u32;
    (number(read_sound), number(write_sound))
}
