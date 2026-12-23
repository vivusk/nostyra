//! Android marshaling only.
mod pad;
mod rewind;
mod state;
use crate::mobile_game_session::{self as game, GameSession, SESSION};
use jni::{
    objects::{JClass, JString},
    sys::{jboolean, jdouble, jint, jintArray, jlong, jshortArray, JNI_FALSE, JNI_TRUE},
    JNIEnv,
};
use std::path::PathBuf;
fn string(env: &mut JNIEnv<'_>, value: JString<'_>) -> Result<PathBuf, String> {
    env.get_string(&value)
        .map(|s| PathBuf::from(String::from(s)))
        .map_err(|e| e.to_string())
}
fn fail(env: &mut JNIEnv<'_>, error: String) {
    let _ = env.throw_new("java/lang/IllegalStateException", error);
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeOpen(
    mut env: JNIEnv,
    _: JClass,
    core: JString,
    rom: JString,
    system: JString,
    save: JString,
    journal: JString,
    states: JString,
) -> jboolean {
    let result = (|| {
        let core = string(&mut env, core)?;
        let rom = string(&mut env, rom)?;
        let system = string(&mut env, system)?;
        let save = string(&mut env, save)?;
        let journal = string(&mut env, journal)?;
        let states = string(&mut env, states)?;
        game::open(core, rom, system, save, journal, states)
    })();
    match result {
        Ok(()) => JNI_TRUE,
        Err(e) => {
            fail(&mut env, e);
            JNI_FALSE
        }
    }
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeFrame(
    mut env: JNIEnv,
    _: JClass,
    buttons: jint,
    video: jboolean,
    audio: jboolean,
) -> jintArray {
    let video = video == JNI_TRUE;
    let audio_enabled = audio == JNI_TRUE;
    let result = game::frame(buttons as u32, video, audio_enabled);
    if let Err(e) = result {
        fail(&mut env, e);
        return std::ptr::null_mut();
    }
    if !video {
        return std::ptr::null_mut();
    }
    SESSION.with(|s| {
        let s = s.borrow();
        let output = &s.as_ref().unwrap().output;
        match env.new_int_array(output.pixels.len() as i32).and_then(|a| {
            env.set_int_array_region(&a, 0, &output.pixels)?;
            Ok(a)
        }) {
            Ok(a) => a.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    })
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeAchievementNotice(
    mut env: JNIEnv,
    _: JClass,
) -> jni::sys::jstring {
    let notice = game::notice();
    match notice {
        Some(notice) => env
            .new_string(notice)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeAchievementIdle(
    _: JNIEnv,
    _: JClass,
) {
    game::idle();
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeRecovered(
    _: JNIEnv,
    _: JClass,
) -> jboolean {
    SESSION.with(|session| {
        if session.borrow().as_ref().is_some_and(|game| game.recovered) {
            JNI_TRUE
        } else {
            JNI_FALSE
        }
    })
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeWidth(
    _: JNIEnv,
    _: JClass,
) -> jint {
    SESSION.with(|s| s.borrow().as_ref().map_or(0, |s| s.output.width as jint))
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeHeight(
    _: JNIEnv,
    _: JClass,
) -> jint {
    SESSION.with(|s| s.borrow().as_ref().map_or(0, |s| s.output.height as jint))
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeFps(
    _: JNIEnv,
    _: JClass,
) -> jdouble {
    SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map_or(60.0, |s| s.core.av_info().timing.fps)
    })
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeRate(
    _: JNIEnv,
    _: JClass,
) -> jdouble {
    SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map_or(48000.0, |s| s.core.av_info().timing.sample_rate)
    })
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeAudio(
    env: JNIEnv,
    _: JClass,
) -> jshortArray {
    SESSION.with(|s| {
        let s = s.borrow();
        let Some(s) = s.as_ref() else {
            return std::ptr::null_mut();
        };
        match env
            .new_short_array(s.output.audio.len() as i32)
            .and_then(|a| {
                env.set_short_array_region(&a, 0, &s.output.audio)?;
                Ok(a)
            }) {
            Ok(a) => a.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    })
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeFlush(
    mut env: JNIEnv,
    _: JClass,
) -> jboolean {
    let r = SESSION.with(|s| {
        s.borrow_mut()
            .as_mut()
            .ok_or("No active session".to_string())?
            .flush()
    });
    match r {
        Ok(()) => JNI_TRUE,
        Err(e) => {
            fail(&mut env, e);
            JNI_FALSE
        }
    }
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeClose(
    _: JNIEnv,
    _: JClass,
    started_at: jlong,
    duration_s: jlong,
) {
    game::close(started_at, duration_s);
}
