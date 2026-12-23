//! macOS: keeps enabled vertex attributes backed by a buffer.
//!
//! GLideN64 (Mupen64Plus-Next) enables its rectangle `barycoords` attribute but gives it
//! a pointer only when its coverage emulation is on. Apple's core profile refuses every
//! draw with an enabled attribute that has no buffer (`GL_INVALID_OPERATION`), so the
//! picture stayed black. The core gets [`enable_vertex_attrib_array`] in place of the
//! driver's function; its shaders never read such an attribute, and a pointer the core
//! sets later replaces ours.

use std::ffi::{c_void, CStr};
use std::sync::OnceLock;

use crate::gl_context_setup::proc_address;

type EnableFn = unsafe extern "C" fn(u32);
type GetIntegerFn = unsafe extern "C" fn(u32, *mut i32);
type GetAttribFn = unsafe extern "C" fn(u32, u32, *mut i32);
type PointerFn = unsafe extern "C" fn(u32, i32, u32, u8, i32, *const c_void);

struct Driver {
    enable: EnableFn,
    get_integer: GetIntegerFn,
    get_attrib: GetAttribFn,
    pointer: PointerFn,
}

static DRIVER: OnceLock<Option<Driver>> = OnceLock::new();

fn load_driver() -> Option<Driver> {
    let load = |name: &CStr| Some(proc_address(name)).filter(|f| !f.is_null());
    // SAFETY: non-null driver entry points, cast to their OpenGL signatures.
    unsafe {
        Some(Driver {
            enable: std::mem::transmute::<*const c_void, EnableFn>(load(
                c"glEnableVertexAttribArray",
            )?),
            get_integer: std::mem::transmute::<*const c_void, GetIntegerFn>(load(
                c"glGetIntegerv",
            )?),
            get_attrib: std::mem::transmute::<*const c_void, GetAttribFn>(load(
                c"glGetVertexAttribiv",
            )?),
            pointer: std::mem::transmute::<*const c_void, PointerFn>(load(
                c"glVertexAttribPointer",
            )?),
        })
    }
}

/// Our replacement for `name`, or `None` to hand out the driver's function. Only for
/// core profiles: compatibility contexts may use attributes without a buffer.
pub(crate) fn replacement(name: &CStr) -> Option<*const c_void> {
    if name != c"glEnableVertexAttribArray" {
        return None;
    }
    DRIVER.get_or_init(load_driver).as_ref()?;
    Some(enable_vertex_attrib_array as EnableFn as *const c_void)
}

unsafe extern "C" fn enable_vertex_attrib_array(index: u32) {
    let Some(driver) = DRIVER.get().and_then(Option::as_ref) else {
        return; // never handed out without a driver
    };
    let (mut attrib_buffer, mut bound_buffer) = (0, 0);
    // SAFETY: called by the core with its context current; the queries write one integer
    // each, and the pointer is an offset into the bound buffer.
    unsafe {
        (driver.enable)(index);
        (driver.get_attrib)(
            index,
            glow::VERTEX_ATTRIB_ARRAY_BUFFER_BINDING,
            &mut attrib_buffer,
        );
        (driver.get_integer)(glow::ARRAY_BUFFER_BINDING, &mut bound_buffer);
        if attrib_buffer == 0 && bound_buffer != 0 {
            (driver.pointer)(index, 4, glow::FLOAT, 0, 0, std::ptr::null());
        }
    }
}
