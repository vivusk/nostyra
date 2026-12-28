//! Runtime port changes on the emulation thread.
use super::{fail, SESSION};
use jni::{
    objects::JClass,
    sys::{jboolean, jint, JNI_FALSE, JNI_TRUE},
    JNIEnv,
};
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeAnalogPad(
    mut env: JNIEnv,
    _: JClass,
    enabled: jboolean,
) -> jboolean {
    let result = SESSION.with(|session| {
        let mut session = session.borrow_mut();
        let game = session.as_mut().ok_or("No active game.")?;
        Ok(game.analog_pad(enabled == JNI_TRUE).into())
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
            game.sticks([lx, ly, rx, ry]);
        } else {
            fail(&mut env, "No active game.".into());
        }
    });
}

/// A pixel of the touch screen; below zero: the pen is up.
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativePen(
    _: JNIEnv,
    _: JClass,
    x: jint,
    y: jint,
) -> jboolean {
    let at = (x >= 0 && y >= 0).then_some([x, y]);
    SESSION.with(|session| {
        let mut session = session.borrow_mut();
        session.as_mut().is_some_and(|game| game.pen(at)).into()
    })
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeLid(
    _: JNIEnv,
    _: JClass,
    closed: jboolean,
) -> jboolean {
    SESSION.with(|session| {
        let mut session = session.borrow_mut();
        let game = session.as_mut();
        game.is_some_and(|game| game.lid(closed == JNI_TRUE)).into()
    })
}

/// How a Wii Remote is held: a place in the core's list.
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeGrip(
    _: JNIEnv,
    _: JClass,
    index: jint,
) -> jboolean {
    SESSION.with(|session| {
        let mut session = session.borrow_mut();
        let grip = usize::try_from(index).ok().zip(session.as_mut());
        grip.is_some_and(|(index, game)| game.grip(index)).into()
    })
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeRumble(
    _: JNIEnv,
    _: JClass,
) -> jint {
    let rumble = SESSION.with(|session| session.borrow().as_ref().map_or(0, |game| game.rumble()));
    rumble.cast_signed()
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
