//! Files, clock and random numbers for the sync itself, which also runs in the browser
//! (`crates/web-cloud-sync`). `std::fs`, `Path::exists` and the like fail there without a
//! word, so nothing outside the parts that only native apps have may use them.

pub(crate) use web_disk::fs::*;
pub(crate) use web_disk::{fill_random, system_now, Instant};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use config_layers::write_atomically;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use std::thread::sleep;

/// Every write is one that replaces the file at once.
#[cfg(target_arch = "wasm32")]
pub(crate) fn write_atomically(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    write(path, bytes)
}

/// Nothing holds a file for a moment there, so there is nothing to wait for.
#[cfg(target_arch = "wasm32")]
pub(crate) fn sleep(_time: std::time::Duration) {}

/// The time on the user's clock.
pub(crate) fn local_now() -> chrono::NaiveDateTime {
    #[cfg(not(target_arch = "wasm32"))]
    return chrono::Local::now().naive_local();
    #[cfg(target_arch = "wasm32")]
    chrono::DateTime::from_timestamp_millis(web_disk::local_millis())
        .unwrap_or_default()
        .naive_utc()
}
