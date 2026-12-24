//! Wall-clock time for cartridges with a real-time clock.

/// Seconds since 1970 in the user's time zone. `None` where there is no clock to ask:
/// plain WebAssembly.
pub fn local_time() -> Option<i64> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    return Some(chrono::Local::now().naive_local().and_utc().timestamp());
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    None
}
