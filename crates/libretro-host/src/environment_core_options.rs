//! `GET_VARIABLE`: answers the core options the host fixes for this session
//! (registry `CoreSpec.fixed_options` + runner `--core-option`); any other key gets
//! `false`, so the core keeps its own default. `GET_VARIABLE_UPDATE` is refused, which
//! means "no update", unless [`CoreSession::set_core_option`] has changed a value since
//! the core last asked: then it answers `true` once.

use std::ffi::{c_void, CStr, CString};

use crate::core_session::CoreSession;
use crate::ffi_disc_message_types::RetroVariable;
use crate::host_context::HostContext;

/// # Safety
/// `data` must be null or point to a `struct retro_variable` whose `key` is null or a
/// NUL-terminated string.
pub(crate) unsafe fn get_variable(ctx: &HostContext, data: *mut c_void) -> bool {
    let var = data.cast::<RetroVariable>();
    if var.is_null() {
        return false;
    }
    // SAFETY: non-null `struct retro_variable *` per the libretro contract.
    let key = unsafe { (*var).key };
    if key.is_null() {
        return false;
    }
    // SAFETY: the core passes a NUL-terminated key.
    let key = unsafe { CStr::from_ptr(key) };
    let Some((_, value)) = ctx.core_options.iter().find(|(k, _)| k.as_c_str() == key) else {
        return false;
    };
    // SAFETY: out-field of the same struct; the CString lives as long as the session, also
    // after another value took its place (`retired_options`),
    // which the libretro contract requires of the returned pointer.
    unsafe { (*var).value = value.as_ptr() };
    true
}

/// # Safety
/// `data` must be null or point to a `bool`.
pub(crate) unsafe fn get_variable_update(ctx: &mut HostContext, data: *mut c_void) -> bool {
    if !ctx.options_changed || data.is_null() {
        return false;
    }
    ctx.options_changed = false;
    // SAFETY: non-null `bool *` per the libretro contract.
    unsafe { data.cast::<bool>().write(true) };
    true
}

impl CoreSession {
    /// Changes the answer for a core option while the game runs. Cores that look for changes
    /// read it before their next frame, others never. Returns whether the value is another one.
    pub fn set_core_option(&mut self, key: &str, value: &str) -> bool {
        let (Ok(key), Ok(value)) = (CString::new(key), CString::new(value)) else {
            tracing::warn!(key, "core option with a NUL byte ignored");
            return false;
        };
        self.ctx_mut().set_core_option(key, value)
    }
}

impl HostContext {
    pub(crate) fn set_core_option(&mut self, key: CString, value: CString) -> bool {
        match self.core_options.iter_mut().find(|(k, _)| *k == key) {
            Some((_, known)) if *known == value => return false,
            Some((_, known)) => {
                let old = std::mem::replace(known, value);
                self.retired_options.push(old);
            }
            None => self.core_options.push((key, value)),
        }
        self.options_changed = true;
        true
    }
}
