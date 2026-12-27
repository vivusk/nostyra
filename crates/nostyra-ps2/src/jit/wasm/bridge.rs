//! The way between Rust, the page and translated code. With `calls`, `memory` of the other
//! machines and the page's own bridge, the only place of this core with unsafe code.
#![allow(unsafe_code)]

use super::code::{self, Writer};
use crate::console::Console;
use crate::ee::cpu::Quad;
use crate::jit::calls::UnitCall;
use crate::jit::units::{CALL, STATE};
use crate::vu::{Registers, Vu};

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

type Enter = unsafe extern "C" fn(*mut Console, i32, u64) -> u64;
type EnterUnit = unsafe extern "C" fn(*mut Registers, *mut u32, u64) -> u64;

/// Memory for what a block has no other place for: flags in the making, a register's old
/// value, a vector on its way.
type Frame = [Quad; 5];
const QUAD_AT: u32 = 64;

/// Addresses that translated code has in it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Places {
    /// The console's main memory or a vector unit's data.
    pub memory: u32,
    /// Where the pages of blocks are listed.
    pub table: u32,
    pub frame: u32,
    pub quad: u32,
}

/// Translated code and its table, both outside of this core's memory.
pub struct Code {
    table: usize,
    frame: Box<Frame>,
}

impl Code {
    /// `nothing` is the block that does not exist.
    pub fn new(nothing: code::Function) -> Option<Self> {
        let stubs = code::stubs(nothing);
        // SAFETY: the page only reads the bytes.
        let table = unsafe { open(stubs.as_ptr(), stubs.len()) };
        (table != 0).then(|| Self {
            table,
            frame: Box::default(),
        })
    }

    pub fn places(&self, memory: &[u8], table: &[u32]) -> Places {
        let frame = self.frame.as_ptr() as u32;
        Places {
            memory: memory.as_ptr() as u32,
            table: table.as_ptr() as u32,
            frame,
            quad: frame + QUAD_AT,
        }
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
    pub fn enter(&self, number: u32, console: &mut Console) -> u64 {
        let slice = console.cpu.slice;
        // SAFETY: `open` gave the number of a function with this very signature. The code
        // behind it uses the console's state, its memory and the table of blocks inside
        // their bounds, and calls the functions of `calls` only with the pointer given
        // here, while no other reference to the console is in use.
        unsafe {
            let enter: Enter = std::mem::transmute(self.table);
            enter(console, slice, number.into())
        }
    }

    /// The same for a program of a vector unit.
    pub fn enter_unit(
        &self,
        number: u32,
        vu: &mut Vu,
        state: &mut [u32; STATE],
        kick: &mut dyn FnMut(&mut Vu, u32),
    ) -> u64 {
        let vu: *mut Vu = vu;
        // SAFETY: the pointer is the one of `call`, and the code uses it only outside.
        let mut kick = |vu: *mut Vu, at: u32| kick(unsafe { &mut *vu }, at);
        let mut call = UnitCall {
            vu,
            kick: &mut kick,
        };
        state[CALL] = (&raw mut call) as u32;
        // SAFETY: as in `enter`: distances into the unit's memory are held inside by the
        // code, `call` lives until it is back, and no other reference to the unit is in
        // use while it runs.
        unsafe {
            let enter: EnterUnit = std::mem::transmute(self.table);
            enter(&raw mut (*vu).reg, state.as_mut_ptr(), number.into())
        }
    }
}

impl Drop for Code {
    fn drop(&mut self) {
        // SAFETY: nothing runs this code any more.
        unsafe { close(self.table) }
    }
}

/// A block that does nothing, for a table where no jump arrives at one.
pub fn nothing() -> code::Function {
    let mut out = Writer::default();
    out.i64(0);
    out.op(0x0F);
    out.finish(&[], &[])
}
