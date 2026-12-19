//! Runtime port changes on the emulation thread.
use super::{fail, GameSession, SESSION};
use jni::{
    objects::JClass,
    sys::{jboolean, jint, JNI_FALSE, JNI_TRUE},
    JNIEnv,
};
use libretro_host::RETRO_DEVICE_JOYPAD;

impl GameSession {
    pub(super) fn restore_pad_device(&mut self) {
        let Some(device) = self.analog_device else {
            return;
        };
        // PCSX retains its protocol state in the save. Replug from a known digital
        // device to reset a restored pad's mode before sending the toggle.
        self.core
            .set_controller_port_devices(&[RETRO_DEVICE_JOYPAD]);
        if self.analog {
            self.core.set_controller_port_devices(&[device]);
            self.dual_shock.replug();
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeAnalogPad(
    mut env: JNIEnv,
    _: JClass,
    enabled: jboolean,
) -> jboolean {
    let result = SESSION.with(|session| {
        let mut session = session.borrow_mut();
        let game = session.as_mut().ok_or("No active game.")?;
        if game.analog_device.is_none() {
            return Ok(JNI_FALSE);
        }
        let enabled = enabled == JNI_TRUE;
        if game.analog != enabled {
            game.analog = enabled;
            game.sticks = [0; 4];
            game.restore_pad_device();
        }
        Ok(JNI_TRUE)
    });
    result.unwrap_or_else(|error: &str| {
        fail(&mut env, error.into());
        JNI_FALSE
    })
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeSticks(
    mut env: JNIEnv,
    _: JClass,
    lx: jint,
    ly: jint,
    rx: jint,
    ry: jint,
) {
    SESSION.with(|session| {
        if let Some(game) = session.borrow_mut().as_mut() {
            game.sticks = [lx, ly, rx, ry].map(|v| v.clamp(-32767, 32767) as i16);
        } else {
            fail(&mut env, "No active game.".into());
        }
    });
}

#[cfg(debug_assertions)]
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSessionTestDriver_takeCoreMessages(
    env: JNIEnv,
    _: JClass,
) -> jni::sys::jstring {
    let messages = SESSION.with(|session| {
        session
            .borrow_mut()
            .as_mut()
            .map_or_else(String::new, |game| {
                game.core.take_core_messages().join("\n")
            })
    });
    env.new_string(messages)
        .map_or(std::ptr::null_mut(), jni::objects::JString::into_raw)
}

#[cfg(debug_assertions)]
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSessionTestDriver_systemRam(
    env: JNIEnv,
    _: JClass,
) -> jni::sys::jbyteArray {
    SESSION.with(|session| {
        session
            .borrow_mut()
            .as_mut()
            .and_then(|game| game.core.system_ram())
            .and_then(|bytes| env.byte_array_from_slice(bytes).ok())
            .map_or(std::ptr::null_mut(), jni::objects::JByteArray::into_raw)
    })
}
