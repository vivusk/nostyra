//! Debug-only C FFI entry point for iOS XCTest achievement fixture runs.
use std::{
    ffi::{c_char, CStr, CString},
    path::Path,
    ptr,
};

const _: () = assert!(crate::ios_ffi_export_names::listed(
    "nostyra_test_achievement_run"
));

fn borrowed(ptr: *const c_char) -> Result<&'static str, String> {
    if ptr.is_null() {
        return Err("Missing argument".into());
    }
    // SAFETY: XCTest passes valid NUL-terminated UTF-8 strings for the duration of the call.
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map_err(|e| e.to_string())
}

#[no_mangle]
pub extern "C" fn nostyra_test_achievement_run(
    core: *const c_char,
    rom: *const c_char,
    fixtures: *const c_char,
    root: *const c_char,
    system: *const c_char,
) -> *mut c_char {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let core = borrowed(core)?;
        let rom = borrowed(rom)?;
        let fixtures = borrowed(fixtures)?;
        let root = borrowed(root)?;
        let system = borrowed(system)?;
        crate::mobile_achievements::fixture_test::run_fixture(
            Path::new(core),
            Path::new(rom),
            Path::new(fixtures),
            Path::new(root),
            system,
        )
    }));
    let message = match result {
        Ok(Ok(())) => "ok".to_owned(),
        Ok(Err(error)) => error,
        Err(_) => "Achievement fixture driver panicked".to_owned(),
    };
    CString::new(message)
        .map(CString::into_raw)
        .unwrap_or(ptr::null_mut())
}
