//! Wall-clock time for cartridges with a real-time clock.

/// Seconds since 1970 in the user's time zone. `None` where there is no clock to ask:
/// WebAssembly, until the page has told the time.
pub fn local_time() -> Option<i64> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    return Some(chrono::Local::now().naive_local().and_utc().timestamp());
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    page_clock::time().map(|(_, local)| local)
}

/// Seconds since 1970 in UTC. `None` as for [`local_time`].
pub fn utc_time() -> Option<i64> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    return Some(chrono::Utc::now().timestamp());
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    page_clock::time().map(|(utc, _)| utc)
}

/// The time as the page last told it.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) mod page_clock {
    use std::sync::Mutex;

    static TIME: Mutex<Option<(i64, i64)>> = Mutex::new(None);

    pub fn time() -> Option<(i64, i64)> {
        TIME.lock().ok().and_then(|time| *time)
    }

    pub fn set_time(utc: i64, local: i64) {
        if let Ok(mut time) = TIME.lock() {
            *time = Some((utc, local));
        }
    }
}
