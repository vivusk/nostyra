//! What the cores that translate programs share: memory for code, and writers for the
//! instructions of ARM64, x86-64 and WebAssembly.
//!
//! The three writers have the same functions under the same names: each does what the ARM64
//! instruction of that name does. A core writes its translator once for all of them, and
//! adds what only it needs around the writer.

#![deny(unsafe_code)]

pub mod arm64;
#[cfg(any(
    all(unix, any(target_arch = "aarch64", target_arch = "x86_64")),
    all(windows, target_arch = "x86_64")
))]
pub mod memory;
pub mod names;
pub mod wasm;
pub mod x64;
