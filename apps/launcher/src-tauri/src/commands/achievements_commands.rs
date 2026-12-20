//! RetroAchievements account commands (M15 phase 06): password login (the password
//! is used for one request, never stored or logged; only username + token go to
//! `<data>/achievements/credentials.json`), logout, the current account, the
//! runner's login env and the reaction to session achievement updates.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Mutex;

use achievements::{
    delete_credentials, load_credentials, login_with_password, Credentials, LoginError, Password,
    UreqTransport, TOKEN_ENV, USER_ENV,
};
#[cfg(any(not(mobile), test))]
use achievements::{save_credentials, ServerTransport};
use config_layers::global_config_path;
use runner_session::AchievementUpdate;
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::app_events::{emit, SessionPayload, ACHIEVEMENTS_CHANGED, RA_LOGGED_OUT};
use crate::app_state::{lock, AppState};
use crate::command_error::{CommandError, CommandResult};
use crate::commands::blocking::run_blocking;
use crate::commands::input_config_view::resolve_global_only;

/// The logged-in account as Settings shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RaAccount {
    pub user: String,
    /// Hardcore / softcore points; known only after a login in this launcher run
    /// (the credentials file holds the username and token only).
    pub points: Option<u32>,
    pub softcore_points: Option<u32>,
}

/// Points of the last login in this run (managed state; never written to disk).
#[derive(Default)]
pub struct RaAccountCache(Mutex<Option<RaAccount>>);

/// Logs in with a password on a blocking task and stores username + token.
#[tauri::command]
pub async fn ra_login(
    app: AppHandle,
    username: String,
    password: String,
) -> CommandResult<RaAccount> {
    // Wrapped at once: the copy is overwritten when dropped (best effort).
    let password = Password::new(password);
    run_blocking(move || {
        let state = app.state::<AppState>();
        let transport = UreqTransport::new(&launcher_user_agent());
        #[cfg(not(mobile))]
        let account = login_and_store(&state.paths.data_root, &transport, &username, &password)?;
        #[cfg(mobile)]
        let account = {
            let name = username.trim();
            if name.is_empty() {
                return Err(CommandError::invalid(
                    "Enter your RetroAchievements username.",
                ));
            }
            let success = login_with_password(&transport, name, &password).map_err(login_error)?;
            let _credentials_guard = crate::mobile_ra_credentials::lock_credentials();
            let previous = crate::mobile_ra_credentials::load(&app).ok().flatten();
            crate::mobile_ra_credentials::save(
                &app,
                &Credentials {
                    user: success.username.clone(),
                    token: success.token.clone(),
                },
            )
            .map_err(|e| CommandError::new("storage", e))?;
            if let Some(prev) = previous {
                if !prev.user.eq_ignore_ascii_case(&success.username) {
                    let prev_root = crate::mobile_ra_credentials::account_root(
                        &state.paths.data_root,
                        &prev.user,
                    );
                    let _ = delete_credentials(&prev_root);
                }
            }
            // Remove any legacy plaintext login and cached login response.
            delete_credentials(&state.paths.data_root).map_err(storage_error)?;
            RaAccount {
                user: success.username,
                points: Some(success.score),
                softcore_points: Some(success.score_softcore),
            }
        };
        *lock(&app.state::<RaAccountCache>().0) = Some(account.clone());
        Ok(account)
    })
    .await
}

/// Clears the stored login. On mobile, the game must be closed first.
#[tauri::command]
pub async fn ra_logout(app: AppHandle) -> CommandResult<()> {
    run_blocking(move || {
        let state = app.state::<AppState>();
        #[cfg(mobile)]
        {
            let session = lock(&state.session);
            if session.is_some() {
                return Err(CommandError::new(
                    "busy",
                    "Close the game before logging out.",
                ));
            }
            let _credentials_guard = crate::mobile_ra_credentials::lock_credentials();
            let _journal_guard = crate::mobile_ra_replay::lock_journal();
            let previous = crate::mobile_ra_credentials::load(&app).ok().flatten();
            crate::mobile_ra_credentials::clear(&app)
                .map_err(|e| CommandError::new("storage", e))?;
            if let Some(credentials) = previous {
                let account_dir = crate::mobile_ra_credentials::account_root(
                    &state.paths.data_root,
                    &credentials.user,
                );
                if let Err(err) = clear_account_cache(&account_dir) {
                    tracing::warn!(%err, "cannot remove RetroAchievements account cache");
                }
            }
        }
        delete_credentials(&state.paths.data_root).map_err(storage_error)?;
        *lock(&app.state::<RaAccountCache>().0) = None;
        tracing::info!("RetroAchievements logout");
        Ok(())
    })
    .await
}

#[cfg(any(mobile, test))]
fn clear_account_cache(account_dir: &Path) -> std::io::Result<()> {
    // Pending unlocks belong to this account and replay after its next login.
    delete_credentials(account_dir)
}

/// The stored login (`None` = logged out), with points when known.
#[tauri::command]
pub fn ra_account(app: AppHandle) -> Option<RaAccount> {
    let state = app.state::<AppState>();
    let cached = lock(&app.state::<RaAccountCache>().0).clone();
    #[cfg(not(mobile))]
    {
        stored_account(&state.paths.data_root, cached)
    }
    #[cfg(mobile)]
    {
        let _ = state;
        crate::mobile_ra_credentials::load(&app)
            .ok()
            .flatten()
            .map(|credentials| {
                cached
                    .filter(|account| account.user.eq_ignore_ascii_case(&credentials.user))
                    .unwrap_or(RaAccount {
                        user: credentials.user,
                        points: None,
                        softcore_points: None,
                    })
            })
    }
}

/// `Nostyra/<version> rcheevos/<version>` (no core clause: the launcher runs none).
pub fn launcher_user_agent() -> String {
    format!(
        "Nostyra/{} {}",
        env!("CARGO_PKG_VERSION"),
        achievements::rcheevos_user_agent_clause()
    )
}

/// Login + credentials write, without Tauri (tests use the fake transport).
#[cfg(any(not(mobile), test))]
pub fn login_and_store(
    data_root: &Path,
    transport: &dyn ServerTransport,
    username: &str,
    password: &Password,
) -> CommandResult<RaAccount> {
    let username = username.trim();
    if username.is_empty() {
        return Err(CommandError::invalid(
            "Enter your RetroAchievements username.",
        ));
    }
    let success = login_with_password(transport, username, password).map_err(login_error)?;
    let credentials = Credentials {
        user: success.username.clone(),
        token: success.token.clone(),
    };
    save_credentials(data_root, &credentials).map_err(storage_error)?;
    tracing::info!(user = %success.username, "RetroAchievements login stored");
    Ok(RaAccount {
        user: success.username,
        points: Some(success.score),
        softcore_points: Some(success.score_softcore),
    })
}

/// The account in the credentials file; cached points only for the same user.
#[cfg(any(not(mobile), test))]
pub fn stored_account(data_root: &Path, cached: Option<RaAccount>) -> Option<RaAccount> {
    let credentials = match load_credentials(data_root) {
        Ok(credentials) => credentials?,
        Err(err) => {
            tracing::warn!(%err, "unreadable achievements credentials file");
            return None;
        }
    };
    Some(
        cached
            .filter(|account| account.user.eq_ignore_ascii_case(&credentials.user))
            .unwrap_or(RaAccount {
                user: credentials.user,
                points: None,
                softcore_points: None,
            }),
    )
}

/// `NOSTYRA_RA_USER` / `NOSTYRA_RA_TOKEN` for the runner `Command` when logged in and
/// achievements are enabled (global layer); empty otherwise. Never argv.
pub fn runner_login_env(data_root: &Path) -> Vec<(OsString, OsString)> {
    let (config, _) = resolve_global_only(&global_config_path(data_root));
    if !config.achievements.enabled {
        return Vec::new();
    }
    match load_credentials(data_root) {
        Ok(Some(credentials)) => vec![
            (USER_ENV.into(), credentials.user.into()),
            (TOKEN_ENV.into(), credentials.token.into()),
        ],
        Ok(None) => Vec::new(),
        Err(err) => {
            tracing::warn!(%err, "unreadable achievements credentials file");
            Vec::new()
        }
    }
}

/// A runner achievement event: refresh the game's tab, or log out on a rejected token.
pub fn on_achievement_update(app: &AppHandle, game_id: i64, update: &AchievementUpdate) {
    match update {
        AchievementUpdate::LoginExpired => handle_login_expired(app),
        _ => emit(app, ACHIEVEMENTS_CHANGED, SessionPayload { game_id }),
    }
}

/// The server rejected the stored token: delete it and tell the UI.
pub fn handle_login_expired(app: &AppHandle) {
    let state = app.state::<AppState>();
    #[cfg(mobile)]
    if let Err(err) = crate::mobile_ra_credentials::clear(app) {
        tracing::warn!(%err, "cannot delete encrypted achievements login");
    }
    if let Err(err) = delete_credentials(&state.paths.data_root) {
        tracing::warn!(%err, "cannot delete expired achievements login");
    }
    *lock(&app.state::<RaAccountCache>().0) = None;
    tracing::info!("RetroAchievements login expired; logged out");
    emit(app, RA_LOGGED_OUT, ());
}

/// Clear an expired Android login only when the same token is still active.
#[cfg(mobile)]
pub fn expire_android_if_current(app: &AppHandle, expected: &Credentials) -> bool {
    let _guard = crate::mobile_ra_credentials::lock_credentials();
    let current = crate::mobile_ra_credentials::load(app).ok().flatten();
    if !crate::mobile_ra_replay::same_login(current.as_ref(), expected) {
        return false;
    }
    if let Err(error) = crate::mobile_ra_credentials::clear(app) {
        tracing::warn!(%error, "cannot clear expired achievements login");
        return false;
    }
    let state = app.state::<AppState>();
    let account_dir =
        crate::mobile_ra_credentials::account_root(&state.paths.data_root, &expected.user);
    if let Err(err) = delete_credentials(&account_dir) {
        tracing::warn!(%err, "cannot clear expired achievements offline cache");
    }
    *lock(&app.state::<RaAccountCache>().0) = None;
    emit(app, RA_LOGGED_OUT, ());
    true
}

/// Login failures as Settings shows them (`login` kind; network kept apart).
fn login_error(err: LoginError) -> CommandError {
    let message = match &err {
        LoginError::InvalidCredentials => "Wrong username or password.".to_owned(),
        LoginError::Network(_) => {
            "Cannot reach RetroAchievements. Check your connection and try again.".to_owned()
        }
        other => format!("Login failed: {other}."),
    };
    let kind = match err {
        LoginError::Network(_) => "network",
        _ => "login",
    };
    CommandError::new(kind, message)
}

fn storage_error(err: std::io::Error) -> CommandError {
    CommandError::new("storage", format!("Cannot update the login file: {err}"))
}

#[cfg(test)]
#[path = "achievements_commands_tests.rs"]
mod tests;
