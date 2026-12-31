//! What Nostyra's own emulator cores share.
//!
//! A core describes its machine with [`Machine`] and [`SavedState`] in plain safe Rust and
//! calls [`export_libretro_core!`] once; the C boundary lives here, in `frontend`.
//!
//! Code comes here when a second core needs it and must stay free of any one system.
#![deny(unsafe_code)]

pub mod bench;
#[cfg(test)]
mod disc_machine_tests;
mod export_macro;
pub mod frontend;
mod host_clock;
mod kept_files;
#[cfg(test)]
mod kit_tests;
pub mod libretro_types;
mod machine;
mod save_file;
mod saved_state;
pub mod state_codec;
mod steps_macro;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub mod web_exports;
mod web_files;
pub mod web_player;
#[cfg(test)]
mod web_player_tests;

pub use host_clock::{local_time, utc_time};
pub use kept_files::KeptFile;
pub use machine::{
    AvInfo, Content, DiscDrive, Input, Machine, Memory, Outputs, Picture, Startup, MAX_PORTS,
};
pub use saved_state::SavedState;
pub use state_codec::{StateCodec, StateItem};
