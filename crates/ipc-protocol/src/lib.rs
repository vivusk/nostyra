//! Contract between the launcher and `nostyra-runner`: stdout JSON-line events,
//! process exit codes, the shared data root, pending play-session files and
//! save-state files (numbered slots and the `auto` resume point) and the log files
//! both write under `<data>/logs/`.
//! Both sides depend on this crate so the contract lives in one place.
//!
//! Feature `native` (desktop): OS data roots, log files and the on-disk game entry
//! lookup. Without it (web edition, wasm32) only the pure naming, path layout and
//! file formats remain.

#![deny(unsafe_code)]

#[cfg(feature = "native")]
mod atomic_file_copy;
#[cfg(feature = "native")]
mod battery_save_source;
mod browser_swap_files;
#[cfg(feature = "native")]
mod core_switch_backup;
mod core_switch_plan;
#[cfg(feature = "native")]
mod data_root_location;
#[cfg(feature = "native")]
mod default_data_root;
mod game_folder_key;
#[cfg(feature = "native")]
pub mod log_files;
#[cfg(feature = "native")]
mod memory_stick_adoption;
#[cfg(feature = "native")]
mod memory_stick_backup;
mod memory_stick_copy_names;
mod memory_stick_saves;
#[cfg(feature = "native")]
mod native_data_roots;
mod packed_state;
mod pending_session_record;
mod rom_key;
mod runner_events;
mod safe_relative_path;
mod save_state_files;
mod shared_data_paths;
mod state_compatibility;
mod state_slot_id;
mod web_state_names;

#[cfg(feature = "native")]
pub use atomic_file_copy::copy_atomically;
#[cfg(feature = "native")]
pub use battery_save_source::{
    battery_save_file, battery_save_source, core_uses_save_file, keep_superseded, BatterySaveSource,
};
pub use browser_swap_files::{is_browser_swap_file, BROWSER_SWAP_FILE_EXT};
#[cfg(feature = "native")]
pub use browser_swap_files::{remove_stale_browser_swap_files, STALE_BROWSER_SWAP_AGE};
#[cfg(feature = "native")]
pub use core_switch_backup::{backup_before_core_switch, CoreSwitchBackup};
pub use core_switch_plan::{copy_suffix, plan_core_switch_backup, CoreSwitchPlan};
#[cfg(feature = "native")]
pub use data_root_location::{
    data_location_file, data_root, read_data_location, write_data_location,
};
#[cfg(feature = "native")]
pub use default_data_root::{choose_default_data_root, default_data_root, DOCUMENTS_DATA_DIR};
pub use game_folder_key::{
    content_id, content_id_of_name, game_entry_name, pick_game_entry_name, CONTENT_ID_LEN,
};
#[cfg(feature = "native")]
pub use game_folder_key::{find_game_entry, resolve_game_entry};
#[cfg(feature = "native")]
pub use memory_stick_adoption::adopt_stick_saves;
pub use memory_stick_copy_names::{save_of_stick_copy, stick_copy_name};
#[cfg(feature = "native")]
pub use memory_stick_saves::may_hold_stick_saves;
pub use memory_stick_saves::{
    memory_stick_save, stick_save_key, INTERRUPTED_STICK_WRITES, UNFINISHED_STICK_FILE_ENDING,
};
#[cfg(feature = "native")]
pub use native_data_roots::{game_config_path_for_game, portable_dir, saves_dir_for_game};
pub use packed_state::{pack_state, unpack_state, UnpackError};
pub use pending_session_record::{pending_session_file_name, PendingSessionRecord};
pub use rom_key::rom_key;
pub use runner_events::{
    decode_event_line, encode_event_line, LauncherCommand, NetplayEndReason, NetplayEvent,
    NetplayRole, NetplayRosterEntry, RunnerEvent,
};
pub use safe_relative_path::is_safe_relative_path;
pub use save_state_files::{
    state_file, state_file_for, state_slot_file, StateSidecar, MAX_STATE_SLOT,
    OWN_CORE_STATE_PREFIX, SIDECAR_FILE_EXT, STATE_FILE_EXT, STATE_SLOT_FILE_EXTS,
    THUMBNAIL_FILE_EXT,
};
pub use shared_data_paths::{
    config_dir, game_config_system_dir, is_card_file_name, pending_sessions_dir, saves_root,
    saves_system_dir, staged_content_dir, system_dir, CARD_FILE_ENDINGS, CONTENT_EEPROM_FILE_NAME,
    DATABASE_FILE_NAME, GAME_CONFIG_EXT, OWN_CLOCK_FILE_NAME, OWN_GAMECUBE_CARD_FILE_NAME,
    OWN_PS2_CARD_FILE_NAME, OWN_WII_SAVES_FILE_NAME, PORTABLE_DATA_DIR, PORTABLE_MARKER_FILE,
    RTC_FILE_NAME, SECOND_CARD_FILE_NAME, SRAM_FILE_NAME,
};
pub use state_compatibility::{state_incompatibility, StateIncompatibility};
pub use state_slot_id::{StateSlotId, AUTO_STATE_STEM};
pub use web_state_names::{web_state_stem, WEB_SRAM_FILE_NAME, WEB_STATE_PREFIX};

/// Clean exit.
pub const EXIT_OK: i32 = 0;
/// Bad command-line arguments (clap's default code).
pub const EXIT_USAGE: i32 = 2;
/// Core library missing, not a libretro core, or wrong API version.
pub const EXIT_CORE_LOAD: i32 = 3;
/// ROM missing, out of size limits, or rejected by the core.
pub const EXIT_ROM_LOAD: i32 = 4;
/// Failure while running (a GPU error mid-game, audio, a core error mid-game). A
/// graphics API this PC lacks is [`EXIT_GRAPHICS`] instead.
pub const EXIT_RUNTIME: i32 = 5;
/// The core needs a GPU API this PC cannot provide (e.g. OpenGL 3.3 for the
/// Nintendo 64): the game never started; a driver update may fix it.
pub const EXIT_GRAPHICS: i32 = 6;

/// Netplay (M20): the core / game cannot run a rollback session.
pub const EXIT_NETPLAY_INELIGIBLE: i32 = 7;
/// Netplay: the host refused this peer (different game, core, options …).
pub const EXIT_NETPLAY_INCOMPATIBLE: i32 = 8;
/// Netplay: the host left the session (guests quit 3 s later).
pub const EXIT_NETPLAY_HOST_LEFT: i32 = 9;

/// libretro API version the host implements (reported by `--probe-core`).
pub const LIBRETRO_API_VERSION: u32 = 1;
