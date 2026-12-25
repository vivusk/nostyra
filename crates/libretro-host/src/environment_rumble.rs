//! Controller motors (`GET_RUMBLE_INTERFACE`): the core tells the host how strong each one
//! turns, the session's owner reads it after a frame and makes real ones turn. Only cores
//! that the registry names get the interface (`CoreSpec::rumble`); to the others the host
//! says no, as it always did.

use std::ffi::{c_uint, c_void};

use crate::core_session::CoreSession;
use crate::host_context::{with_current, HostContext};

pub(crate) const RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE: c_uint = 23;
/// Ports a core can address; more than any of our systems has.
const PORTS: usize = 8;

/// Strength of the strong and the weak motor (`RETRO_RUMBLE_STRONG`, `RETRO_RUMBLE_WEAK`).
pub type Rumble = [u16; 2];
pub(crate) type RumbleOfPorts = [Rumble; PORTS];

type SetRumbleState = unsafe extern "C" fn(port: c_uint, effect: c_uint, strength: u16) -> bool;

/// `struct retro_rumble_interface`.
#[repr(C)]
pub(crate) struct RetroRumbleInterface {
    pub set_rumble_state: SetRumbleState,
}

/// # Safety
/// `data` must be null or point to a `struct retro_rumble_interface`.
pub(crate) unsafe fn rumble_interface(ctx: &HostContext, data: *mut c_void) -> bool {
    if data.is_null() || ctx.rumble.is_none() {
        return false;
    }
    let interface = RetroRumbleInterface {
        set_rumble_state: set_state,
    };
    // SAFETY: non-null `struct retro_rumble_interface *` out-param.
    unsafe { data.cast::<RetroRumbleInterface>().write(interface) };
    true
}

unsafe extern "C" fn set_state(port: c_uint, effect: c_uint, strength: u16) -> bool {
    with_current(false, |ctx| {
        let motors = ctx.rumble.as_mut().and_then(|r| r.get_mut(port as usize));
        let motor = motors.and_then(|motors| motors.get_mut(effect as usize));
        motor.map(|motor| *motor = strength).is_some()
    })
}

impl CoreSession {
    /// What the core last told the motors of the controller in `port` to do. They keep
    /// turning until it says otherwise. Still, for cores without the interface.
    pub fn rumble(&self, port: usize) -> Rumble {
        let ports = self.ctx().rumble.as_ref();
        ports.and_then(|r| r.get(port)).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment_callback::environment;
    use crate::host_context::run_with_test_ctx;

    fn ask(data: *mut c_void) -> bool {
        // SAFETY: null, or the type documented for the command.
        unsafe { environment(RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE, data) }
    }

    unsafe extern "C" fn nothing(_: c_uint, _: c_uint, _: u16) -> bool {
        false
    }

    #[test]
    fn motors_are_kept_per_port() {
        let ctx = run_with_test_ctx(
            |ctx| ctx.rumble = Some(RumbleOfPorts::default()),
            || {
                assert!(!ask(std::ptr::null_mut()));
                let mut interface = RetroRumbleInterface {
                    set_rumble_state: nothing,
                };
                assert!(ask((&raw mut interface).cast()));
                let set = |port, effect, strength| {
                    // SAFETY: the function the host just gave; it takes plain integers.
                    unsafe { (interface.set_rumble_state)(port, effect, strength) }
                };
                assert!(set(0, 0, 100) && set(1, 1, 200) && set(0, 0, 300));
                assert!(!set(8, 0, 1) && !set(0, 2, 1));
            },
        );
        let rumble = ctx.rumble.unwrap();
        assert_eq!(rumble[..3], [[300, 0], [0, 200], [0, 0]]);
    }

    #[test]
    fn no_motors_unless_the_session_wants_them() {
        run_with_test_ctx(
            |_| {},
            || {
                let mut interface = RetroRumbleInterface {
                    set_rumble_state: nothing,
                };
                assert!(!ask((&raw mut interface).cast()));
            },
        );
    }
}
