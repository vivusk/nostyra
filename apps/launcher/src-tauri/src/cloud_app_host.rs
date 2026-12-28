//! Tauri side of the cloud jobs: the app handle as [`CloudHost`], game / library
//! lookups in the database, and the triggers — push after a session, the launcher
//! start pass, Sync now — plus `setup` (startup pass + main window close-wait).

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use cloud_sync::{Choice, SyncOptions};
use config_layers::{CloudConfig, CloudProviderId};
use storage_db::GameListQuery;
use tauri::{AppHandle, Manager};

use crate::app_events::emit;
use crate::app_state::{lock, AppState};
use crate::cloud_close_wait::on_close_requested;
use crate::cloud_core_choice_sync::choices_belong_to;
use crate::cloud_game_result::SyncGameResult;
use crate::cloud_game_sync::{CloudCtx, CloudHost};
use crate::cloud_library_pass::{PassGame, PassRequest};
use crate::cloud_provider_factory::{
    cloud_config, current_account, sync_scope, syncs_system, AccountState, CloudAccount,
};
#[cfg(not(target_os = "ios"))]
use crate::cloud_sync_jobs::spawn_post_session_job;
#[cfg(target_os = "ios")]
use crate::cloud_sync_jobs::spawn_post_session_job_with;
use crate::cloud_sync_jobs::{notify_post_session, spawn_pass, GameSyncRequest};
use crate::cloud_sync_state::CloudSyncState;
use crate::cloud_unit_guard::account_sync_units;
use crate::commands::game_data_target::GameDataTarget;

impl CloudHost for AppHandle {
    fn ctx(&self) -> CloudCtx<'_> {
        let state = self.state::<AppState>().inner();
        CloudCtx {
            data_root: &state.paths.data_root,
            session: &state.session,
            cloud: &state.cloud,
        }
    }

    fn unit_is_current(
        &self,
        game_ids: &[i64],
        unit: &cloud_sync::SyncUnit,
        account: &str,
    ) -> bool {
        if unit.is_core_choices() {
            return choices_belong_to(&self.ctx(), account);
        }
        let state = self.state::<AppState>();
        let conn = state.db();
        game_ids.iter().any(|&id| {
            let Ok(Some(game)) = storage_db::get_game(&conn, id) else {
                return false;
            };
            account_sync_units(
                &state.paths.data_root,
                &GameDataTarget::from_game(&game),
                account,
            )
            .is_ok_and(|units| units.contains(unit))
        })
    }

    fn notify(&self, event: &str, payload: serde_json::Value) {
        emit(self, event, payload);
    }
}

/// The signed-in account, or the `Skipped` reason the UI shows.
fn ready_account(
    data_root: &Path,
    cloud: &CloudSyncState,
    config: &CloudConfig,
) -> Result<CloudAccount, SyncGameResult> {
    let reason = match current_account(data_root, cloud, config) {
        AccountState::Ready(account) => return Ok(account),
        AccountState::Off => "signed out",
        AccountState::NeedsSignIn(reason) => reason,
        AccountState::Unavailable(_) => "provider not available yet",
    };
    Err(skipped(reason))
}

/// What syncing `game_id` with `options` needs, or why it is skipped (signed out,
/// no content id, …).
pub fn game_request(
    state: &AppState,
    game_id: i64,
    options: SyncOptions,
) -> Result<GameSyncRequest, SyncGameResult> {
    let target =
        GameDataTarget::load_identified(state, game_id).map_err(|err| skipped(&err.message))?;
    request_for(
        &state.paths.data_root,
        &state.cloud,
        game_id,
        &target,
        options,
    )
}

/// [`game_request`] for an already loaded game (tests: no database).
pub fn request_for(
    data_root: &Path,
    cloud: &CloudSyncState,
    game_id: i64,
    target: &GameDataTarget,
    options: SyncOptions,
) -> Result<GameSyncRequest, SyncGameResult> {
    let config = cloud_config(data_root);
    request_with_config(data_root, cloud, game_id, target, options, &config)
}

fn request_with_config(
    data_root: &Path,
    cloud: &CloudSyncState,
    game_id: i64,
    target: &GameDataTarget,
    options: SyncOptions,
    config: &CloudConfig,
) -> Result<GameSyncRequest, SyncGameResult> {
    if !syncs_system(config.provider, &target.system) {
        return Err(skipped("This system is unavailable for cloud sync."));
    }
    let account = ready_account(data_root, cloud, config)?;
    let units = account_sync_units(data_root, target, &account.account_key).map_err(skipped)?;
    Ok(GameSyncRequest {
        game_id,
        scope: sync_scope(config),
        account,
        units,
        options,
    })
}

fn skipped(reason: &str) -> SyncGameResult {
    SyncGameResult::Skipped {
        reason: reason.to_string(),
    }
}

/// Library games eligible for this provider (`ids` = only these).
fn library_games(
    state: &AppState,
    provider: CloudProviderId,
    account: &str,
    ids: Option<&[i64]>,
) -> Vec<PassGame> {
    let games = match storage_db::list_games(&state.db(), &GameListQuery::default()) {
        Ok(games) => games,
        Err(err) => {
            tracing::warn!(target: "cloud_sync", %err, "cannot list games");
            return Vec::new();
        }
    };
    games
        .iter()
        .filter(|game| syncs_system(provider, &game.platform_id))
        .filter(|game| ids.is_none_or(|ids| ids.contains(&game.id)))
        .filter_map(|game| {
            let target = GameDataTarget::from_game(game);
            let units = account_sync_units(&state.paths.data_root, &target, account).ok()?;
            Some(PassGame {
                game_id: game.id,
                units,
            })
        })
        .collect()
}

/// After `finish_session` freed the slot: push the game's units in the background.
pub fn spawn_push_after_session(app: &AppHandle, game_id: i64) {
    push_if_current(app, game_id, |_| true);
}

#[cfg(any(mobile, test))]
pub(crate) fn defer_push(
    root: std::path::PathBuf,
    destination: crate::mobile_save_owner::OwnerBinding,
    work: impl FnOnce(&dyn Fn(&CloudAccount) -> bool) + Send + 'static,
) {
    tauri::async_runtime::spawn_blocking(move || {
        let current = || {
            crate::mobile_save_owner::selected(&root)
                .ok()
                .flatten()
                .as_ref()
                == Some(&destination)
        };
        if current() {
            work(&|account| account.account_key == destination.key() && current());
        }
    });
}

#[cfg(mobile)]
pub fn spawn_mobile_push(
    app: &AppHandle,
    game_id: i64,
    destination: crate::mobile_save_owner::OwnerBinding,
) {
    let handle = app.clone();
    let root = app.state::<AppState>().paths.data_root.clone();
    defer_push(root, destination, move |current| {
        push_if_current(&handle, game_id, current)
    });
}

fn push_if_current(app: &AppHandle, game_id: i64, current: impl FnOnce(&CloudAccount) -> bool) {
    static NEXT_SYNC_ID: AtomicU32 = AtomicU32::new(0);
    let state = app.state::<AppState>();
    let data_root = &state.paths.data_root;
    let config = cloud_config(data_root);
    if config.provider == CloudProviderId::Off {
        return;
    }
    let Ok(target) = GameDataTarget::load(&state, game_id) else {
        return;
    };
    if !syncs_system(config.provider, &target.system) {
        return;
    }
    let sync_id = NEXT_SYNC_ID.fetch_add(1, Ordering::Relaxed);
    match request_with_config(
        data_root,
        &state.cloud,
        game_id,
        &target,
        SyncOptions::both(),
        &config,
    ) {
        Ok(request) => {
            if current(&request.account) {
                #[cfg(target_os = "ios")]
                {
                    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    let guard = crate::ios_sync_tree::BackgroundWorkGuard::begin(app, stop.clone());
                    spawn_post_session_job_with(app.clone(), request, sync_id, stop, move || {
                        drop(guard);
                    });
                }
                #[cfg(not(target_os = "ios"))]
                spawn_post_session_job(app.clone(), request, sync_id);
            }
        }
        Err(result) => notify_post_session(app, game_id, sync_id, Some(&result)),
    }
}

/// A pass over the library (`games` = `None`) or some games, with an optional
/// bulk choice. `Err(reason)` when there is no usable account.
pub fn start_pass(
    app: &AppHandle,
    games: Option<&[i64]>,
    choice: Option<Choice>,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    let config = cloud_config(&state.paths.data_root);
    let account = match ready_account(&state.paths.data_root, &state.cloud, &config) {
        Ok(account) => account,
        Err(SyncGameResult::Skipped { reason }) => return Err(reason),
        Err(_) => return Err("cloud unavailable".to_string()),
    };
    let scope = sync_scope(&config);
    let (handle, ids) = (app.clone(), games.map(<[i64]>::to_vec));
    let account_key = account.account_key.clone();
    // The library enumeration (db + a `read_dir` per game) runs on the pass thread:
    // the startup trigger calls this from the Tauri `setup` hook (cold start, F2).
    spawn_pass(app.clone(), account, scope, move || PassRequest {
        games: library_games(
            &handle.state::<AppState>(),
            config.provider,
            &account_key,
            ids.as_deref(),
        ),
        choice,
        only_changed: ids.is_none() && choice.is_none(),
    });
    Ok(())
}

/// Launcher start: background pass unless `NOSTYRA_OFFLINE=1`, turned off, a game
/// runs or nothing is signed in.
fn spawn_startup_cloud_sync(app: &AppHandle, data_root: &Path) {
    let skip = if std::env::var("NOSTYRA_OFFLINE").is_ok_and(|value| value == "1") {
        Some("offline mode")
    } else if !cloud_config(data_root).sync_on_start {
        Some("turned off")
    } else if lock(&app.state::<AppState>().session).is_some() {
        Some("a game is running")
    } else {
        None
    };
    if let Some(reason) = skip {
        tracing::info!(target: "cloud_sync", reason, "startup cloud sync skipped");
        return;
    }
    if let Err(reason) = start_pass(app, None, None) {
        tracing::info!(target: "cloud_sync", %reason, "startup cloud sync skipped");
    }
}

#[cfg(target_os = "ios")]
static FOREGROUND_APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

/// Retry unfinished saves under the same rules as the cold-start pass.
#[cfg(target_os = "ios")]
pub fn on_app_foreground() {
    let Some(app) = FOREGROUND_APP.get() else {
        return;
    };
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if state.cloud.account_changing.load(Ordering::SeqCst)
            || !state.cloud.wait_for_no_job(std::time::Duration::ZERO)
        {
            return;
        }
        crate::mobile_local_folder_account::recover_grants(app);
        spawn_startup_cloud_sync(app, &state.paths.data_root);
    });
}

/// `lib.rs` setup hook: startup pass + close-wait on the main window.
pub fn setup(app: &AppHandle) {
    #[cfg(target_os = "ios")]
    let _ = FOREGROUND_APP.set(app.clone());
    let data_root = app.state::<AppState>().paths.data_root.clone();
    #[cfg(mobile)]
    {
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            crate::mobile_local_folder_account::recover_grants(&handle);
            spawn_startup_cloud_sync(&handle, &data_root)
        });
    }
    #[cfg(not(mobile))]
    spawn_startup_cloud_sync(app, &data_root);
    let Some(window) = app.get_webview_window("main") else {
        tracing::warn!("no main window: cloud close-wait not installed");
        return;
    };
    let handle = app.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            on_close_requested(&handle, api);
        }
    });
}
