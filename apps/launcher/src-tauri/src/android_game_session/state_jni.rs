use super::{fail, GameSession, SESSION};
use jni::{
    objects::JClass,
    sys::{jboolean, jint, JNI_TRUE},
    JNIEnv,
};

fn with_session(
    env: &mut JNIEnv,
    action: impl FnOnce(&mut GameSession) -> Result<jint, String>,
) -> jint {
    let result = SESSION.with(|session| {
        let mut session = session.borrow_mut();
        action(session.as_mut().ok_or("No active game.")?)
    });
    result.unwrap_or_else(|error| {
        fail(env, error);
        0
    })
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeStateSlots(
    mut env: JNIEnv,
    _: JClass,
) -> jint {
    with_session(&mut env, |game| Ok(game.slots.occupied()))
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeState(
    mut env: JNIEnv,
    _: JClass,
    slot: jint,
    load: jboolean,
) -> jint {
    with_session(&mut env, |game| {
        if load == JNI_TRUE {
            game.slots.load(slot, &mut game.core)?;
            game.restore_pad_device();
            game.clear_rewind();
            if let Some(achievements) = &mut game.achievements {
                achievements.state_loaded();
            }
        } else {
            game.slots.save(slot, &mut game.core)?;
        }
        Ok(game.slots.occupied())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeStateSlotRange(
    mut env: JNIEnv,
    _: JClass,
) -> jint {
    with_session(&mut env, |game| {
        let (first, last) = game.slots.range();
        Ok((jint::from(first) << 8) | jint::from(last))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeStateNotice(
    env: JNIEnv,
    _: JClass,
) -> jni::sys::jstring {
    SESSION
        .with(|s| s.borrow_mut().as_mut()?.slots.take_notice())
        .and_then(|msg| env.new_string(msg).ok())
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeStateDirectory(
    env: JNIEnv,
    _: JClass,
) -> jni::sys::jstring {
    SESSION.with(|session| {
        session
            .borrow()
            .as_ref()
            .and_then(|game| {
                env.new_string(game.slots.directory().to_string_lossy())
                    .ok()
            })
            .map_or(std::ptr::null_mut(), |path| path.into_raw())
    })
}
