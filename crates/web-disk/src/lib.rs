//! Files, clock and random numbers for code that runs on every platform and in a browser
//! worker. On `wasm32` the functions of `std` that do the same always fail or panic, so such
//! code calls these ([`fs`], [`Instant`], [`system_now`], [`fill_random`]) and none of
//! `Path::exists`, `is_file`, `is_dir` or `metadata` (`scripts/check-wasm-crates.sh` looks
//! for them). Elsewhere everything here is `std` itself.
//!
//! In the browser the page's worker answers the calls (`apps/launcher/src/backend/web/cloud`).
//! Its file functions are asynchronous: the worker enters the module through
//! `WebAssembly.promising`, and the calls suspend it. Only one call may run at a time.
//!
//! One rule is stricter there: a created [`fs::File`] exists only once [`fs::File::sync_all`]
//! has succeeded. A file that is dropped before is thrown away.

#[cfg(target_arch = "wasm32")]
#[path = "web_fs.rs"]
pub mod fs;
#[cfg(target_arch = "wasm32")]
mod host;
#[cfg(target_arch = "wasm32")]
mod web_clock;
#[cfg(target_arch = "wasm32")]
pub use host::{fetch, fill_random, log, Fetched};
#[cfg(target_arch = "wasm32")]
pub use web_clock::{local_millis, system_now, Instant};

#[cfg(not(target_arch = "wasm32"))]
#[path = "native_fs.rs"]
pub mod fs;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{fill_random, system_now, Instant};
