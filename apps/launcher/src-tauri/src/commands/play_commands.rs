//! Play: spawns the runner for a game (one session at a time) and hands it to the
//! session worker (`play_session_worker`), which follows it until it ends. Online
//! sessions (M20, `netplay_commands`) come through [`start_game`] too.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use ipc_protocol::StateSlotId;
use runner_session::{spawn_runner_session, DEFAULT_LAUNCH_TIMEOUT};
use tauri::{AppHandle, Manager, State};

use crate::app_events::{emit, CORE_FALLBACK_NOTICE};
use crate::app_state::{lock, ActiveSession, AppState, SessionControl};
use crate::cloud_unit_guard::{clear_units_for_play, session_unit_keys};
use crate::command_error::{CommandError, CommandResult};
use crate::commands::achievements_mode::{hardcore_for_game, launch_load_slot};
use crate::commands::bios_required_check::require_bios;
use crate::commands::blocking::run_blocking;
use crate::commands::game_data_target::GameDataTarget;
use crate::commands::netplay_guest_core::session_core;
use crate::commands::netplay_room_flow::NetplayPlay;
use crate::commands::play_launch_builder::build_runner_launch;
use crate::commands::play_session_worker::{spawn_session_worker, SessionNetplay};
use crate::commands::save_state_commands::load_state_args;
use crate::content_hashing::ensure_identified;
use crate::core_fallback_notice::take_notice;
use crate::gamepad_capture_state::GamepadCapture;

/// Launches `game_id`, optionally loading save-state slot `load_state` (`0..=9` or
/// `"auto"` = Continue from the resume point) at start (runner `--load-state N|auto`;
/// an empty/incompatible slot only shows an error in-game, a failed resume boots
/// fresh; never a state in achievement hardcore). The ROM path comes from the
/// database, never from the UI. Runs off the main thread (cloud apply-pass wait).
#[tauri::command]
pub async fn play_game(
    app: AppHandle,
    game_id: i64,
    load_state: Option<StateSlotId>,
) -> CommandResult<()> {
    run_blocking(move || start_game(&app, game_id, load_state, None)).await
}

/// First step of Play: reads a game that was only listed so far, with `game-read-progress`
/// events. False when `cancel_prepare_game` came first.
#[tauri::command]
pub async fn prepare_game(app: AppHandle, game_id: i64) -> CommandResult<bool> {
    run_blocking(move || ensure_identified(&app.state::<AppState>(), game_id)).await
}

/// The user does not want to wait for [`prepare_game`].
#[tauri::command]
pub fn cancel_prepare_game(state: State<'_, AppState>, game_id: i64) {
    state.hashing.cancel(game_id);
}

/// Checks, claims the session slot and spawns the runner; `netplay` adds the online
/// flags + env (always softcore: the runner drops to softcore too).
pub(crate) fn start_game(
    app: &AppHandle,
    game_id: i64,
    load_state: Option<StateSlotId>,
    netplay: Option<NetplayPlay>,
) -> CommandResult<()> {
    #[cfg(mobile)]
    {
        if netplay.is_some() || matches!(load_state, Some(StateSlotId::Numbered(_))) {
            return Err(CommandError::invalid(
                "Launching numbered save states and online play are unavailable on mobile.",
            ));
        }
        return crate::mobile_game_launch::start(
            app,
            game_id,
            load_state == Some(StateSlotId::Auto),
        );
    }
    #[allow(unreachable_code)]
    let state = app.state::<AppState>();
    if !ensure_identified(&state, game_id)? {
        return Err(CommandError::invalid("Starting the game was cancelled."));
    }
    let game = storage_db::get_game(&state.db(), game_id)?
        .ok_or_else(|| CommandError::invalid("This game is no longer in the library."))?;
    let target = GameDataTarget::from_game(&game);
    let hardcore = netplay.is_none() && hardcore_for_game(&state.paths.data_root, &target);
    let load_args = load_state_args(launch_load_slot(load_state, hardcore))?;
    if game.missing {
        return Err(CommandError::invalid(
            "The ROM file was not found. Rescan your library.",
        ));
    }
    let (resolution, core) = session_core(
        netplay.as_ref().and_then(|play| play.core),
        &state.paths.data_root,
        &state.paths.cores_dir,
        &game.platform_id,
    )?;
    // A core without an HLE BIOS (PS2) needs a valid dump: typed error → BIOS picker.
    require_bios(
        &ipc_protocol::system_dir(&state.paths.data_root),
        resolution.core,
        &game.platform_id,
    )?;
    // The runner must own the pads alone: stop any capture (waits until SDL is
    // dropped) and refuse new ones until the session is registered (then the
    // capture's own session check refuses). Taken before the session lock: a
    // capture checks the session while holding the capture lock.
    let capture = app.state::<GamepadCapture>();
    let _no_capture = capture.block_for_play()?;
    // Lock order session → core_download (same as download_core) and session → cloud
    // job (`cloud_sync_state`): checking and claiming happen under the session lock, so
    // Play never overlaps a core update or a cloud sync of the game's units.
    let mut session_slot = lock(&state.session);
    if session_slot.is_some() {
        return Err(CommandError::new("session", "A game is already running."));
    }
    // A confirmed deletion may have completed while Play was preparing the core.
    if !storage_db::get_game(&state.db(), game_id)?.is_some_and(|current| {
        !current.missing && current.rom_path == game.rom_path && current.sha1 == game.sha1
    }) {
        return Err(CommandError::invalid(
            "The game is no longer available. Refresh the library and try again.",
        ));
    }
    if lock(&state.core_download).is_some() {
        return Err(CommandError::new(
            "core",
            "Wait for the core download to finish.",
        ));
    }
    // A cloud job on this game's units: a transfer is cancelled, an apply pass
    // (renames, ms-scale) is waited for. Never refused because of an upload.
    let unit_keys = session_unit_keys(&target);
    clear_units_for_play(&state.cloud, &unit_keys);
    let resources = app.path().resource_dir().ok();
    let launch = build_runner_launch(
        &state.paths,
        resources.as_deref(),
        game,
        core,
        load_args,
        netplay.as_ref(),
    );
    let session = spawn_runner_session(&launch, DEFAULT_LAUNCH_TIMEOUT).map_err(|err| {
        CommandError::new("session", format!("Cannot start the game runner: {err}"))
    })?;
    let control = SessionControl {
        killer: session.killer.clone(),
        cancelled: Arc::default(),
    };
    *session_slot = Some(ActiveSession {
        game_id,
        unit_keys,
        control: Some(control),
    });
    drop(session_slot);
    tracing::info!(
        game_id,
        pid = session.pid,
        core = resolution.core.id,
        online = netplay.is_some(),
        "game session started"
    );
    let notice = take_notice(
        &mut lock(&state.seen_core_fallbacks),
        &target.system,
        &resolution,
    );
    if let Some(notice) = notice {
        tracing::warn!(?notice, "the chosen core is not available");
        emit(app, CORE_FALLBACK_NOTICE, notice);
    }
    let netplay = netplay.map(|play| SessionNetplay {
        role: play.role,
        start: play.start,
    });
    spawn_session_worker(app.clone(), session, game_id, netplay);
    Ok(())
}

/// Running game id, if any (UI state after a reload).
#[tauri::command]
pub fn get_active_session(state: State<'_, AppState>) -> Option<i64> {
    lock(&state.session).as_ref().map(|s| s.game_id)
}

/// Online lobby Cancel: ends the runner (it has no command channel; nothing was
/// played yet). The session then ends as usual, without an error toast.
#[tauri::command]
pub fn quit_session(state: State<'_, AppState>) {
    let session = lock(&state.session);
    if let Some(control) = session.as_ref().and_then(|s| s.control.as_ref()) {
        control.cancelled.store(true, Ordering::SeqCst);
        control.killer.kill();
        tracing::info!("game session cancelled");
    }
}
