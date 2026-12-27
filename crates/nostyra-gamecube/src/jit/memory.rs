//! Memory that holds and runs translated code, and the calls between that and Rust. The
//! only place of this core with unsafe code.
#![allow(unsafe_code)]

use crate::console::Console;
use crate::cpu::Cpu;

/// A stretch of memory that may be written and executed.
pub struct CodeMemory {
    start: *mut u32,
    words: usize,
}

// SAFETY: the memory belongs to this value alone.
unsafe impl Send for CodeMemory {}

#[cfg(target_os = "macos")]
extern "C" {
    fn pthread_jit_write_protect_np(on: std::ffi::c_int);
    fn sys_icache_invalidate(start: *mut std::ffi::c_void, bytes: usize);
}

#[cfg(target_os = "macos")]
const FLAGS: i32 = libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_JIT;
#[cfg(not(target_os = "macos"))]
const FLAGS: i32 = libc::MAP_PRIVATE | libc::MAP_ANON;

impl CodeMemory {
    /// `None` where the system does not allow it.
    pub fn new(words: usize) -> Option<Self> {
        let access = libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC;
        // SAFETY: a new private mapping, not tied to a file.
        let start = unsafe { libc::mmap(std::ptr::null_mut(), words * 4, access, FLAGS, -1, 0) };
        (start != libc::MAP_FAILED).then_some(Self {
            start: start.cast(),
            words,
        })
    }

    pub fn words(&self) -> usize {
        self.words
    }

    /// Puts code at `at` and makes the processor see it.
    pub fn write(&mut self, at: usize, code: &[u32]) {
        assert!(at + code.len() <= self.words);
        // SAFETY: the range is inside the mapping; writing is allowed for this thread
        // between the two switches; nothing runs this memory meanwhile, as the thread that
        // owns it is here.
        unsafe {
            #[cfg(target_os = "macos")]
            pthread_jit_write_protect_np(0);
            let to = self.start.add(at);
            std::ptr::copy_nonoverlapping(code.as_ptr(), to, code.len());
            #[cfg(target_os = "macos")]
            {
                pthread_jit_write_protect_np(1);
                sys_icache_invalidate(to.cast(), code.len() * 4);
            }
            #[cfg(not(target_os = "macos"))]
            clear_cache(to as usize, code.len() * 4);
        }
    }

    /// Runs translated code from `at` until it comes back; tells whether it is in a
    /// loop that only waits.
    pub fn enter(&self, entry: usize, at: usize, console: &mut Console, table: &[u32]) -> bool {
        type Entry = unsafe extern "C" fn(
            *mut Cpu,
            *mut u8,
            *const u32,
            *const u32,
            *const u32,
            *mut Console,
            *mut u8,
        ) -> u64;
        assert!(entry < self.words && at < self.words);
        let console: *mut Console = console;
        // SAFETY: `entry` is the code that `stubs` wrote for this very signature. It uses
        // the pointers inside the blocks they come from, and calls the functions below
        // only with the `console` given here, while no other reference to it is in use.
        unsafe {
            let run: Entry = std::mem::transmute(self.start.add(entry));
            let cpu = &raw mut (*console).cpu;
            let ram = (*console).ram.as_mut_ptr();
            let cache = (*console).cache.as_mut_ptr();
            let goal = self.start.add(at);
            run(cpu, ram, table.as_ptr(), self.start, goal, console, cache) != 0
        }
    }
}

/// Makes the instruction cache forget a range.
///
/// # Safety
/// The range must be mapped.
#[cfg(not(target_os = "macos"))]
unsafe fn clear_cache(start: usize, bytes: usize) {
    use std::arch::asm;
    let end = start + bytes;
    // SAFETY: cache maintenance changes no memory, and the caller vouches for the range.
    unsafe {
        for at in (start & !63..end).step_by(64) {
            asm!("dc cvau, {}", in(reg) at);
        }
        asm!("dsb ish");
        for at in (start & !63..end).step_by(64) {
            asm!("ic ivau, {}", in(reg) at);
        }
        asm!("dsb ish", "isb");
    }
}

impl Drop for CodeMemory {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `new`.
        unsafe { libc::munmap(self.start.cast(), self.words * 4) };
    }
}

/// Values cross as they lie in the console's memory, first byte lowest.
macro_rules! crossing {
    ($($read:ident $write:ident $from:ident $to:ident $type:ty;)*) => {
        $(
            unsafe extern "C" fn $read(console: *mut Console, at: u32, _: u64) -> u64 {
                // SAFETY: see `enter`.
                u64::from(unsafe { &mut *console }.$from(at).swap_bytes())
            }
            unsafe extern "C" fn $write(console: *mut Console, at: u32, value: u64) -> u64 {
                // SAFETY: see `enter`.
                unsafe { &mut *console }.$to(at, (value as $type).swap_bytes());
                0
            }
        )*
    };
}

crossing! {
    slow_read8 slow_write8 read8 write8 u8;
    slow_read16 slow_write16 read16 write16 u16;
    slow_read32 slow_write32 read32 write32 u32;
    slow_read64 slow_write64 read64 write64 u64;
}

unsafe extern "C" fn burst(console: *mut Console, _: u32, _: u64) -> u64 {
    // SAFETY: see `enter`.
    unsafe { &mut *console }.burst();
    0
}

unsafe extern "C" fn execute(console: *mut Console, code: u32, _: u64) -> u64 {
    // SAFETY: see `enter`.
    unsafe { &mut *console }.execute(code);
    0
}

/// Addresses of the functions that translated code calls.
pub struct Calls {
    pub reads: [u64; 4],
    pub writes: [u64; 4],
    pub burst: u64,
    pub execute: u64,
}

pub fn calls() -> Calls {
    type Call = unsafe extern "C" fn(*mut Console, u32, u64) -> u64;
    let address = |call: Call| call as usize as u64;
    Calls {
        reads: [slow_read8, slow_read16, slow_read32, slow_read64].map(|c| address(c as Call)),
        writes: [slow_write8, slow_write16, slow_write32, slow_write64].map(|c| address(c as Call)),
        burst: address(burst),
        execute: address(execute),
    }
}
