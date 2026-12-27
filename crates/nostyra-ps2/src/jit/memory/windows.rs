//! Memory for code on Windows, for processors of the x86 family: these see by themselves
//! that code was written.

use windows_sys::Win32::System::Memory::{
    VirtualAlloc, VirtualFree, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE,
};

pub fn reserve(bytes: usize) -> Option<*mut u8> {
    let how = MEM_RESERVE | MEM_COMMIT;
    // SAFETY: new memory at an address that the system chooses.
    let start = unsafe { VirtualAlloc(std::ptr::null(), bytes, how, PAGE_EXECUTE_READWRITE) };
    (!start.is_null()).then_some(start.cast())
}

/// # Safety
/// `start` is that of one call of `reserve`, and nothing uses it after.
pub unsafe fn release(start: *mut u8, _bytes: usize) {
    // SAFETY: the caller vouches for it. The size must be 0: all of it goes.
    unsafe { VirtualFree(start.cast(), 0, MEM_RELEASE) };
}

/// Copies code to where it runs.
///
/// # Safety
/// The goal must lie in memory of `reserve` that no thread runs meanwhile.
pub unsafe fn write(to: *mut u8, from: *const u8, bytes: usize) {
    // SAFETY: the caller vouches for the ranges.
    unsafe { std::ptr::copy_nonoverlapping(from, to, bytes) };
}
