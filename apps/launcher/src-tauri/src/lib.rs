//! Nostyra launcher backend (Tauri 2): thin command layer over the workspace crates
//! (storage-db, game-library, artwork-cache, core-manager, runner-session). Long work
//! runs on worker threads and reports through events (`app_events`).

#![deny(unsafe_code)]

/// Links Tauri's `resource.lib` (see `build.rs`) into the unit test exe. Without its manifest
/// Windows loads comctl32 v5, which has no `TaskDialogIndirect` (used by the dialog plugin),
/// and the exe does not start (0xC0000139).
#[cfg(all(test, target_env = "msvc"))]
mod test_manifest {
    #[link(name = "resource", kind = "dylib")]
    extern "C" {}
}

#[cfg(any(not(mobile), test))]
mod achievements_journal_flush;
#[cfg(target_os = "android")]
mod android_drive_auth;
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod android_game_session_jni;
#[cfg_attr(target_os = "ios", path = "ios_licence_texts.rs")]
mod android_leave_app;
mod android_licence_texts;
mod android_rom_tree;
mod android_sync_tree;
mod app_events;
mod app_state;
mod asset_scope_dirs;
mod bug_report_system_info;
mod bug_report_zip;
mod bundled_core_path;
#[cfg(test)]
mod cloud_android_folder_flow_tests;
mod cloud_app_host;
mod cloud_change_detection;
mod cloud_close_wait;
mod cloud_core_choice_sync;
mod cloud_game_result;
mod cloud_game_sync;
#[cfg_attr(target_os = "ios", allow(dead_code))]
mod cloud_google_drive_account;
mod cloud_job_guard;
mod cloud_library_pass;
#[cfg_attr(target_os = "ios", allow(dead_code))]
mod cloud_oauth_account_cleanup;
mod cloud_provider_factory;
mod cloud_sync_jobs;
mod cloud_sync_state;
mod cloud_unit_guard;
mod command_error;
mod command_handlers;
mod commands;
mod content_hashing;
mod core_fallback_notice;
#[cfg(any(not(target_os = "android"), test))]
mod dat_file_path;
mod data_folder_move;
#[cfg(not(target_os = "ios"))]
mod gamepad_capture_filter;
mod gamepad_capture_state;
#[cfg(not(target_os = "ios"))]
mod gamepad_capture_thread;
#[cfg(any(target_os = "ios", test))]
mod ios_drive_auth;
#[cfg(target_os = "ios")]
mod ios_rom_tree;
#[cfg(target_os = "ios")]
mod ios_sync_tree;
mod legacy_game_files_migration;
mod log_secret_scrub;
mod metadata_self_heal;
#[cfg(any(mobile, test))]
mod mobile_account_saves;
#[cfg(mobile)]
mod mobile_achievements;
mod mobile_controls_editor;
#[cfg(any(target_os = "android", test))]
mod mobile_core_change_backup;
#[cfg(any(mobile, test))]
mod mobile_core_library_id;
#[cfg(any(mobile, test))]
mod mobile_core_notices;
#[cfg(mobile)]
mod mobile_drive_account;
#[cfg(any(mobile, test))]
#[cfg_attr(not(all(target_os = "ios", feature = "ios-bench")), allow(dead_code))]
mod mobile_frame_timing;
#[cfg(mobile)]
mod mobile_game_launch;
#[cfg(any(mobile, test))]
mod mobile_game_saves;
#[cfg(mobile)]
mod mobile_game_session;
#[cfg(any(mobile, test))]
mod mobile_launch_notice;
#[cfg(any(mobile, test))]
mod mobile_launch_phase;
#[cfg(mobile)]
mod mobile_library_scan;
#[cfg(any(mobile, test))]
mod mobile_library_scan_core;
#[cfg(any(mobile, test))]
mod mobile_local_folder_account;
#[cfg(any(mobile, test))]
mod mobile_pad_input;
mod mobile_platform_catalog;
#[cfg(mobile)]
mod mobile_ra_credentials;
#[cfg(any(mobile, test))]
mod mobile_ra_replay;
#[cfg(any(mobile, test))]
mod mobile_resume_location;
#[cfg(mobile)]
mod mobile_rom_files;
mod mobile_rom_uri;
#[cfg(any(mobile, test))]
mod mobile_save_checkpoint;
#[cfg(any(mobile, test))]
mod mobile_save_owner;
#[cfg(any(mobile, test))]
mod mobile_save_pair;
#[cfg(any(mobile, test))]
mod mobile_shared_state_files;
#[cfg(any(mobile, test))]
mod mobile_staged_game;
#[cfg(any(mobile, test))]
mod mobile_state_container;
#[cfg(any(mobile, test))]
#[cfg_attr(not(mobile), allow(dead_code))]
mod mobile_state_slots;
#[cfg(any(mobile, test))]
mod mobile_sync_tree_replies;
#[cfg(any(mobile, test))]
mod mobile_token_budget;
#[cfg(any(mobile, test))]
#[cfg_attr(not(mobile), allow(dead_code))]
mod mobile_touch_controls;
mod relinked_game_files;
pub mod runner_binary_path;
mod shader_presets_dir;
mod shared_catalogs;
mod update_check_settings;
mod update_check_status;
mod update_release_feed;
mod update_release_rules;
mod update_release_types;

#[cfg(test)]
mod cloud_play_guard_tests;
#[cfg(test)]
mod cloud_sync_flow_tests;
#[cfg(test)]
mod cloud_test_harness;
#[cfg(test)]
mod cloud_unit_guard_tests;
#[cfg(test)]
mod mobile_dreamcast_core_tests;
#[cfg(all(test, unix))]
mod mobile_gamecube_core_tests;
#[cfg(test)]
mod mobile_psp_core_tests;
#[cfg(test)]
mod mobile_psx_core_tests;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use ipc_protocol::log_files::{init_logging, LogFileKind, LogFileRequest};
use tauri::webview::PageLoadEvent;
use tauri::Manager;

use crate::app_state::AppState;
use crate::commands::achievements_commands;
use crate::gamepad_capture_state::GamepadCapture;

#[cfg(all(target_os = "ios", debug_assertions))]
#[allow(unsafe_code)]
mod ios_achievement_test_ffi;
#[cfg(any(target_os = "ios", test))]
mod ios_ffi_export_names;
#[cfg(test)]
mod ios_ffi_header_parity_tests;
#[cfg(target_os = "ios")]
#[allow(unsafe_code)]
mod ios_game_session_ffi;

#[cfg(mobile)]
#[tauri::mobile_entry_point]
pub fn mobile_run() {
    if let Err(error) = run() {
        tracing::error!(%error, "launcher failed");
    }
}

/// Starts the launcher window and blocks until the app exits.
pub fn run() -> anyhow::Result<()> {
    let started = Instant::now();
    let first_load_logged = AtomicBool::new(false);
    start_launcher_logging();

    let builder = tauri::Builder::default();
    #[cfg(target_os = "ios")]
    let builder = builder.plugin(ios_rom_tree::init());
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(android_rom_tree::init())
        .plugin(android_sync_tree::init());
    #[cfg(target_os = "android")]
    let builder = builder.plugin(android_drive_auth::init());
    builder
        .plugin(tauri_plugin_dialog::init())
        // Rust-side use only: no link interception, no capability for the UI.
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .manage(GamepadCapture::default())
        .manage(achievements_commands::RaAccountCache::default())
        .setup(|app| {
            #[cfg(mobile)]
            {
                mobile_drive_account::set_app(app.handle());
                mobile_local_folder_account::set_app(app.handle());
            }
            let state = AppState::init(app.handle())?;
            // Before any Play: old `<rom key>` save folders get their content id.
            legacy_game_files_migration::migrate_legacy_game_files_at_startup(
                &state.paths.data_root,
                &state.db(),
            );
            asset_scope_dirs::allow_artwork_dir(app.handle(), &state.paths.artwork_dir)?;
            asset_scope_dirs::allow_saves_dir(app.handle(), &state.paths.data_root)?;
            asset_scope_dirs::allow_badge_cache_dir(app.handle(), &state.paths.data_root)?;
            app.manage(state);
            metadata_self_heal::start(app.handle());
            content_hashing::start(app.handle());
            #[cfg(not(mobile))]
            achievements_journal_flush::spawn_startup_flush(app.handle());
            #[cfg(mobile)]
            mobile_ra_replay::start(app.handle());
            cloud_app_host::setup(app.handle());
            Ok(())
        })
        // Cold-start metric (PDR G1: < 1.5 s): process start → first page loaded.
        .on_page_load(move |_webview, payload| {
            if payload.event() == PageLoadEvent::Finished
                && !first_load_logged.swap(true, Ordering::Relaxed)
            {
                let ms = started.elapsed().as_millis();
                tracing::info!(startup_ms = ms, "launcher window ready");
            }
        })
        .invoke_handler(command_handlers::invoke_handler())
        .run(tauri::generate_context!())?;
    Ok(())
}

/// stderr plus `<data>/logs/launcher-YYYYMMDD-HHMMSS.log` (same data root `AppState`
/// opens; old logs are cleaned up first). A data-folder change restarts the app, so the
/// new folder gets a fresh log.
fn start_launcher_logging() {
    let data_root = ipc_protocol::data_root();
    let request = data_root.as_deref().map(|data_root| LogFileRequest {
        data_root,
        kind: LogFileKind::Launcher,
        label: None,
    });
    if let Some(path) = init_logging(request) {
        tracing::info!(log_file = %path.display(), "launcher log file");
    }
}
