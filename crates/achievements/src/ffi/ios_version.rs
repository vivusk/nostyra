//! iOS OS product version via `sysctlbyname("kern.osproductversion", ...)`
//! (no device model or identifier).

use std::ffi::{c_char, c_int, c_void};

extern "C" {
    fn sysctlbyname(
        name: *const c_char,
        oldp: *mut c_void,
        oldlenp: *mut usize,
        newp: *const c_void,
        newlen: usize,
    ) -> c_int;
}

/// Returns the iOS product version string (e.g. `"17.5"`), or `None` if unavailable.
pub fn ios_version() -> Option<String> {
    const NAME: &[u8] = b"kern.osproductversion\0";
    let mut buf = [0u8; 64];
    let mut len = buf.len();
    // SAFETY: `NAME` is NUL-terminated; `buf` is writable for `len` bytes; `newp` is null.
    let rc = unsafe {
        sysctlbyname(
            NAME.as_ptr().cast(),
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null(),
            0,
        )
    };
    if rc != 0 || len == 0 {
        return None;
    }
    let slice = &buf[..len.min(buf.len())];
    let trimmed = slice.split(|&b| b == 0).next()?;
    let text = std::str::from_utf8(trimmed).ok()?.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_owned())
    }
}
