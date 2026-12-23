//! Synchronous C ABI. All calls are confined to the owning emulation thread.
use crate::mobile_game_session::{self as game, GameSession};
use std::{
    cell::Cell,
    ffi::{c_char, CStr, CString},
    path::PathBuf,
    ptr,
};

thread_local! { static ERROR: Cell<Option<String>> = const { Cell::new(None) }; }

fn guarded<T: Default>(action: impl FnOnce() -> Result<T, String>) -> T {
    let error = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(action)) {
        Ok(Ok(value)) => return value,
        Ok(Err(error)) => error,
        Err(_) => "Game session panicked".to_owned(),
    };
    let _ = ERROR.try_with(|slot| slot.set(Some(error)));
    T::default()
}
fn session<T>(action: impl FnOnce(&mut GameSession) -> Result<T, String>) -> Result<T, String> {
    game::SESSION.with(|s| action(s.borrow_mut().as_mut().ok_or("No active game.")?))
}
fn owned(value: Option<String>) -> Result<*mut c_char, String> {
    value.map_or(Ok(ptr::null_mut()), |v| {
        CString::new(v)
            .map(CString::into_raw)
            .map_err(|e| e.to_string())
    })
}
fn path(value: *const c_char) -> Result<PathBuf, String> {
    if value.is_null() {
        return Err("Missing path".into());
    }
    // SAFETY: the caller supplies a NUL-terminated string valid throughout open.
    let value = unsafe { CStr::from_ptr(value) }
        .to_str()
        .map_err(|e| e.to_string())?;
    if value.is_empty() {
        return Err("Empty path".into());
    }
    Ok(value.into())
}

macro_rules! export {
    ($name:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty, $body:expr) => {
        const _: () = assert!(crate::ios_ffi_export_names::listed(stringify!($name)));
        #[no_mangle]
        extern "C" fn $name($($arg: $ty),*) -> $ret {
            guarded(|| $body)
        }
    }
}
mod pad;
mod rewind;
mod state;

export!(
    nostyra_game_open(
        core: *const c_char,
        rom: *const c_char,
        system: *const c_char,
        save: *const c_char,
        journal: *const c_char,
        states: *const c_char,
    ) -> bool,
    {
        game::open(
            path(core)?,
            path(rom)?,
            path(system)?,
            path(save)?,
            path(journal)?,
            path(states)?,
        )?;
        Ok(true)
    }
);
export!(
    nostyra_game_take_error() -> *mut c_char,
    owned(ERROR.take())
);
export!(nostyra_string_free(value: *mut c_char) -> (), {
    if !value.is_null() {
        // SAFETY: Swift returns an owned string from this API exactly once.
        drop(unsafe { CString::from_raw(value) });
    }
    Ok(())
});
export!(
    nostyra_game_frame(buttons: u32, video: bool, audio: bool) -> bool,
    {
        game::frame(buttons, video, audio)?;
        Ok(true)
    }
);
export!(
    nostyra_game_pixels(width: *mut u32, height: *mut u32) -> *const u32,
    session(|s| {
        if width.is_null() || height.is_null() {
            return Err("Missing dimensions".into());
        }
        // SAFETY: Swift supplies two writable UInt32 output arguments.
        unsafe {
            width.write(s.output.width);
            height.write(s.output.height);
        }
        Ok(if s.output.pixels.is_empty() {
            ptr::null()
        } else {
            s.output.pixels.as_ptr().cast()
        })
    })
);
export!(
    nostyra_game_audio(len: *mut usize) -> *const i16,
    session(|s| {
        if len.is_null() {
            return Err("Missing sample count".into());
        }
        // SAFETY: Swift supplies writable size_t storage.
        unsafe {
            len.write(s.output.audio.len());
        }
        Ok(if s.output.audio.is_empty() {
            ptr::null()
        } else {
            s.output.audio.as_ptr()
        })
    })
);
export!(
    nostyra_game_fps() -> f64,
    session(|s| Ok(s.core.av_info().timing.fps))
);
export!(
    nostyra_game_sample_rate() -> f64,
    session(|s| Ok(s.core.av_info().timing.sample_rate))
);
export!(
    nostyra_game_recovered() -> bool,
    session(|s| Ok(s.recovered))
);
export!(
    nostyra_game_flush() -> bool,
    session(|s| s.flush().map(|_|true))
);
export!(
    nostyra_game_close(started_at: i64, duration_s: i64) -> (),
    {
        game::close(started_at, duration_s);
        Ok(())
    }
);
export!(
    nostyra_game_achievement_notice() -> *mut c_char,
    owned(game::notice())
);
export!(
    nostyra_game_achievement_idle() -> (),
    { game::idle(); Ok(()) }
);

#[repr(C)]
pub(crate) struct NostyraFrameTiming {
    count: u64,
    mean_us: f64,
    p50_us: u64,
    p95_us: u64,
    p99_us: u64,
    max_us: u64,
    over_budget_count: u64,
    budget_us: u64,
}

export!(
    nostyra_game_bench_available() -> bool,
    Ok(cfg!(feature = "ios-bench"))
);

#[cfg(feature = "ios-bench")]
export!(
    nostyra_game_frame_timing(out: *mut NostyraFrameTiming) -> bool,
    session(|s| {
        if out.is_null() {
            return Err("Missing timing output".into());
        }
        let summary = s.frame_timing.take_summary();
        let value = NostyraFrameTiming {
            count: summary.count,
            mean_us: summary.mean_us,
            p50_us: summary.p50_us,
            p95_us: summary.p95_us,
            p99_us: summary.p99_us,
            max_us: summary.max_us,
            over_budget_count: summary.over_budget_count,
            budget_us: summary.budget_us,
        };
        // SAFETY: Swift supplies a writable NostyraFrameTiming pointer.
        unsafe {
            out.write(value);
        }
        Ok(true)
    })
);

#[cfg(not(feature = "ios-bench"))]
export!(
    nostyra_game_frame_timing(_out: *mut NostyraFrameTiming) -> bool,
    Ok(false)
);

export!(nostyra_background_work_expired(task_id: u64) -> (), {
    crate::ios_sync_tree::background_work_expired(task_id);
    Ok(())
});

export!(nostyra_app_will_enter_foreground() -> (), {
    crate::cloud_app_host::on_app_foreground();
    Ok(())
});
