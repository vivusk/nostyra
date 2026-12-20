use super::{GameSession, SESSION};
use crate::mobile_game_session::Step;
use jni::{
    objects::JClass,
    sys::{jboolean, jint},
    JNIEnv,
};
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeRewindEnable(
    _: JNIEnv,
    _: JClass,
    megabytes: jint,
) -> jboolean {
    SESSION.with(|session| {
        session
            .borrow_mut()
            .as_mut()
            .is_some_and(|game| game.enable_rewind(megabytes))
            .into()
    })
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeRewindCapture(
    _: JNIEnv,
    _: JClass,
) -> jboolean {
    SESSION.with(|session| {
        session
            .borrow_mut()
            .as_mut()
            .is_some_and(GameSession::capture_rewind)
            .into()
    })
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeRewindStep(
    _: JNIEnv,
    _: JClass,
) -> jint {
    SESSION.with(|session| {
        session
            .borrow_mut()
            .as_mut()
            .map_or(Step::Disabled, GameSession::step_rewind) as jint
    })
}
