use super::{GameSession, SESSION};
use jni::{
    objects::JClass,
    sys::{jboolean, jint},
    JNIEnv,
};
use libretro_host::{HostError, SavestateContext};
use rewind_ring::RewindRing;

const CONTEXT: SavestateContext = SavestateContext::RunaheadSameInstance;
const MAX_MEGABYTES: jint = 32;

// Matches the rewind result codes in GameSession.kt.
#[repr(i32)]
enum Step {
    Disabled = -1,
    Exhausted = 0,
    Restored = 1,
}

pub(super) struct History {
    ring: RewindRing,
    buffer: Vec<u8>,
}

impl GameSession {
    pub(super) fn clear_rewind(&mut self) {
        if let Some(history) = &mut self.rewind {
            history.ring.clear();
        }
        self.rewind_preview = false;
    }

    fn enable_rewind(&mut self, megabytes: jint) -> bool {
        if !self.rewind_supported
            || self.core.serialization_quirks().incomplete()
            || !(1..=MAX_MEGABYTES).contains(&megabytes)
        {
            return false;
        }
        self.rewind = Some(History {
            ring: RewindRing::new((megabytes as usize) << 20),
            buffer: Vec::new(),
        });
        true
    }

    fn capture_rewind(&mut self) -> bool {
        let Some(history) = &mut self.rewind else {
            return false;
        };
        match self.core.serialize_into(&mut history.buffer, CONTEXT) {
            Ok(_) => history.ring.push(&history.buffer),
            Err(HostError::SerializeNotReady) => {}
            Err(error) => {
                tracing::warn!(%error, "Android rewind capture failed; rewind disabled");
                self.rewind = None;
                return false;
            }
        }
        true
    }

    fn step_rewind(&mut self) -> Step {
        let Some(history) = &mut self.rewind else {
            return Step::Disabled;
        };
        let Some(state) = history.ring.pop() else {
            return Step::Exhausted;
        };
        if let Err(error) = self.core.unserialize_from(state, CONTEXT) {
            tracing::warn!(%error, "Android rewind restore failed; rewind disabled");
            self.rewind = None;
            return Step::Disabled;
        }
        if let Some(achievements) = &mut self.achievements {
            achievements.state_loaded();
        }
        // The next frame presents a preview of the restored state. Achievement
        // evaluation resumes with the first forward gameplay frame.
        self.rewind_preview = true;
        Step::Restored
    }
}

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
