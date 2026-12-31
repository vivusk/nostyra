//! Memory for code on macOS, Linux and Android.

/// Memory of Apple's kind is made for translators: on their own processors each thread
/// switches between writing and running it, on Intel's it is both at once.
#[cfg(target_os = "macos")]
const FLAGS: i32 = libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_JIT;
#[cfg(not(target_os = "macos"))]
const FLAGS: i32 = libc::MAP_PRIVATE | libc::MAP_ANON;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
extern "C" {
    fn pthread_jit_write_protect_np(on: std::ffi::c_int);
    fn sys_icache_invalidate(start: *mut std::ffi::c_void, bytes: usize);
}

pub fn reserve(bytes: usize) -> Option<*mut u8> {
    let access = libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC;
    // SAFETY: a new private mapping, not tied to a file.
    let start = unsafe { libc::mmap(std::ptr::null_mut(), bytes, access, FLAGS, -1, 0) };
    (start != libc::MAP_FAILED).then_some(start.cast())
}

/// # Safety
/// `start` and `bytes` are those of one call of `reserve`, and nothing uses them after.
pub unsafe fn release(start: *mut u8, bytes: usize) {
    // SAFETY: the caller vouches for it.
    unsafe { libc::munmap(start.cast(), bytes) };
}

/// Copies code and makes the processor see it.
///
/// # Safety
/// The goal must lie in memory of `reserve` that no thread runs meanwhile.
pub unsafe fn write(to: *mut u8, from: *const u8, bytes: usize) {
    // SAFETY: the caller vouches for the ranges; writing is allowed for this thread between
    // the two switches.
    unsafe {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        pthread_jit_write_protect_np(0);
        std::ptr::copy_nonoverlapping(from, to, bytes);
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            pthread_jit_write_protect_np(1);
            sys_icache_invalidate(to.cast(), bytes);
        }
        #[cfg(all(not(target_os = "macos"), target_arch = "aarch64"))]
        clear_cache(to as usize, bytes);
    }
}

/// Makes the instruction cache forget a range. Processors of the x86 family see by
/// themselves that code was written.
///
/// # Safety
/// The range must be mapped.
#[cfg(all(not(target_os = "macos"), target_arch = "aarch64"))]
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
