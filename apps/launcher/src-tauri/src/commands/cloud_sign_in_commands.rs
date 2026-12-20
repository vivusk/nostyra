//! Settings → Cloud saves sign-in / sign-out. The Local folder provider has no
//! sign-in (`cloud_set_local_folder`); Google Drive signs in through the system
//! browser + loopback (`cloud_google_drive_account`); OneDrive / Dropbox answer
//! `cloud_unavailable` until their phases (05–06). Sign-out keeps every save, here
//! and in the cloud.

#[cfg(not(mobile))]
use std::sync::atomic::AtomicBool;
#[cfg(not(mobile))]
use std::sync::atomic::Ordering;
#[cfg(not(mobile))]
use std::sync::Arc;

#[cfg(any(not(mobile), test))]
use cloud_sync::SignInError;
use config_layers::{global_config_path, set_layer_value, CloudProviderId, Value};
use tauri::{AppHandle, Manager};

use crate::app_events::{emit, CLOUD_STATUS_CHANGED};
use crate::app_state::{lock, AppState};
#[cfg(not(mobile))]
use crate::cloud_google_drive_account::{
    cloud_http_transport, google_credentials, google_sign_in, store_google_sign_in,
};
#[cfg(not(mobile))]
use crate::cloud_oauth_account_cleanup::forget_oauth_account;
use crate::cloud_provider_factory::{cloud_config, provider_name};
use crate::cloud_sync_state::CloudStatus;
use crate::command_error::{CommandError, CommandResult};
use crate::commands::blocking::run_blocking;
use crate::commands::cloud_commands::{current_status, sign_in_removal_error, CloudStatusView};

/// Starts the browser sign-in for an OAuth provider; on success the provider is
/// selected and the account stored. Waits up to 5 min (Cancel: `cloud_cancel_sign_in`).
#[tauri::command]
#[cfg(not(mobile))]
pub async fn cloud_sign_in(
    app: AppHandle,
    provider: CloudProviderId,
) -> CommandResult<CloudStatusView> {
    let credentials = match provider {
        CloudProviderId::GoogleDrive => google_credentials(),
        _ => None,
    }
    .ok_or_else(|| sign_in_refusal(provider))?;
    run_blocking(move || {
        let state = app.state::<AppState>();
        let cancel = Arc::new(AtomicBool::new(false));
        *lock(&state.cloud.sign_in_cancel) = Some(cancel.clone());
        let transport = cloud_http_transport();
        let open_browser = |url: &str| {
            if let Err(err) = tauri_plugin_opener::open_url(url, None::<&str>) {
                tracing::warn!(target: "cloud_sync", %err, "cannot open the browser for sign-in");
            }
        };
        let result = google_sign_in(transport.as_ref(), credentials, open_browser, &cancel);
        {
            // A newer sign-in may own the slot now: leave its Cancel reachable.
            let mut slot = lock(&state.cloud.sign_in_cancel);
            if slot.as_ref().is_some_and(|held| Arc::ptr_eq(held, &cancel)) {
                *slot = None;
            }
        }
        let signed = result.map_err(sign_in_error)?;
        store_google_sign_in(&state.paths.data_root, &signed).map_err(|err| {
            CommandError::new("storage", format!("Cannot store the sign-in: {err}"))
        })?;
        *lock(&state.cloud.account) = None;
        *state.cloud.status() = CloudStatus::default();
        tracing::info!(target: "cloud_sync", provider = provider.as_str(), "cloud saves signed in");
        emit(&app, CLOUD_STATUS_CHANGED, serde_json::json!({}));
        Ok(current_status(&state))
    })
    .await
}

#[tauri::command]
#[cfg(mobile)]
pub async fn cloud_sign_in(
    app: AppHandle,
    provider: CloudProviderId,
) -> CommandResult<CloudStatusView> {
    if provider != CloudProviderId::GoogleDrive {
        return Err(sign_in_refusal(provider));
    }
    #[cfg(target_os = "ios")]
    if crate::ios_drive_auth::ios_google_credentials().is_none() {
        return Err(sign_in_refusal(provider));
    }
    run_blocking(move || {
        let _account_guard = crate::mobile_save_owner::lock_account_mutation();
        let state = app.state::<AppState>();
        let _change = crate::mobile_save_owner::AccountChangeGuard::begin(&state.cloud);
        state.cloud.stop_running();
        if !state
            .cloud
            .wait_for_no_job(std::time::Duration::from_secs(15))
        {
            return Err(CommandError::new(
                "busy",
                "Wait for the current cloud sync to stop.",
            ));
        }
        let pending = crate::mobile_save_owner::pending();
        #[cfg(target_os = "ios")]
        if let Some(binding) = pending
            .as_ref()
            .filter(|b| b.provider == CloudProviderId::GoogleDrive)
        {
            crate::ios_drive_auth::clear_token_if_unused(&app, &state.paths.data_root, &binding.id)
                .map_err(|e| CommandError::new("storage", e.to_string()))?;
        }
        crate::mobile_save_owner::clear_pending();
        crate::mobile_local_folder_account::release_if_unused(
            &app,
            &state,
            pending.as_ref().and_then(|b| b.uri.clone()),
        );
        #[cfg(target_os = "android")]
        let sign_in_result = crate::android_drive_auth::sign_in(&app, &state);
        #[cfg(target_os = "ios")]
        let sign_in_result = crate::ios_drive_auth::sign_in(&app, &state);
        sign_in_result.map_err(|error| match error {
            crate::mobile_drive_account::SignInFailure::Cloud(error) => {
                CommandError::new("cloud_sign_in", error.to_string())
            }
            crate::mobile_drive_account::SignInFailure::Confirmation(email) => CommandError::new(
                "cloud_account_confirmation",
                format!("Use {email} for this device's saves?"),
            ),
        })?;
        *lock(&state.cloud.account) = None;
        *state.cloud.status() = CloudStatus::default();
        emit(&app, CLOUD_STATUS_CHANGED, serde_json::json!({}));
        Ok(current_status(&state))
    })
    .await
}

#[tauri::command]
pub async fn cloud_confirm_android_account(app: AppHandle) -> CommandResult<CloudStatusView> {
    #[cfg(mobile)]
    return run_blocking(move || {
        let _account_guard = crate::mobile_save_owner::lock_account_mutation();
        let state = app.state::<AppState>();
        let _change = crate::mobile_save_owner::AccountChangeGuard::begin(&state.cloud);
        state.cloud.stop_running();
        if !state
            .cloud
            .wait_for_no_job(std::time::Duration::from_secs(15))
        {
            return Err(CommandError::new(
                "busy",
                "Wait for the current cloud sync to stop.",
            ));
        }
        let session = lock(&state.session);
        if session.is_some() {
            return Err(CommandError::new(
                "busy",
                "Close the game before switching accounts.",
            ));
        }
        let old = crate::mobile_save_owner::selected(&state.paths.data_root)
            .ok()
            .flatten();
        crate::mobile_local_folder_account::confirm_pending(&app, &state)
            .map_err(|error| CommandError::new("cloud_sign_in", error.to_string()))?;
        drop(session);
        crate::mobile_local_folder_account::release_if_unused(
            &app,
            &state,
            old.as_ref().and_then(|b| b.uri.clone()),
        );
        #[cfg(target_os = "ios")]
        if crate::ios_drive_auth::recover_tokens(&app, &state.paths.data_root).is_err() {
            tracing::warn!(target: "cloud_sync", "Drive Keychain cleanup deferred until next launch");
        }
        *lock(&state.cloud.account) = None;
        *state.cloud.status() = CloudStatus::default();
        drop(_change);
        let _ = crate::cloud_app_host::start_pass(&app, None, None);
        emit(&app, CLOUD_STATUS_CHANGED, serde_json::json!({}));
        Ok(current_status(&state))
    })
    .await;
    #[cfg(not(mobile))]
    {
        let _ = app;
        Err(CommandError::new(
            "cloud_unavailable",
            "This action is available on mobile only.",
        ))
    }
}

/// Why `cloud_sign_in(provider)` cannot run in this version.
pub fn sign_in_refusal(provider: CloudProviderId) -> CommandError {
    match provider {
        CloudProviderId::Off => CommandError::invalid("Choose a cloud provider first."),
        CloudProviderId::LocalFolder => {
            CommandError::invalid("The Local folder needs no sign-in: choose the folder.")
        }
        #[cfg(not(target_os = "android"))]
        CloudProviderId::GoogleDrive => CommandError::new(
            "cloud_unavailable",
            "Google Drive sign-in is missing its OAuth client configuration.",
        ),
        http => CommandError::new(
            "cloud_unavailable",
            format!(
                "{} sign-in is not available in this version yet.",
                provider_name(http)
            ),
        ),
    }
}

/// A failed sign-in for the UI (messages carry no codes / tokens).
#[cfg(any(not(mobile), test))]
pub fn sign_in_error(err: SignInError) -> CommandError {
    match err {
        SignInError::Cancelled => CommandError::invalid("Sign-in cancelled."),
        SignInError::TimedOut => CommandError::invalid("Sign-in timed out. Try again."),
        other => CommandError::new("cloud_sign_in", other.to_string()),
    }
}

/// Cancels a waiting browser sign-in (no-op when none runs).
#[cfg(not(mobile))]
#[tauri::command]
pub fn cloud_cancel_sign_in(state: tauri::State<'_, AppState>) {
    if let Some(cancel) = lock(&state.cloud.sign_in_cancel).as_ref() {
        cancel.store(true, Ordering::SeqCst);
    }
}

#[cfg(mobile)]
#[tauri::command]
pub async fn cloud_cancel_sign_in(app: AppHandle) -> CommandResult<()> {
    run_blocking(move || {
        let _guard = crate::mobile_save_owner::lock_account_mutation();
        let state = app.state::<AppState>();
        let pending = crate::mobile_save_owner::pending();
        #[cfg(target_os = "ios")]
        if let Some(binding) = pending
            .as_ref()
            .filter(|b| b.provider == CloudProviderId::GoogleDrive)
        {
            crate::ios_drive_auth::clear_token_if_unused(&app, &state.paths.data_root, &binding.id)
                .map_err(|e| CommandError::new("storage", e.to_string()))?;
        }
        crate::mobile_save_owner::clear_pending();
        crate::mobile_local_folder_account::release_if_unused(
            &app,
            &state,
            pending.as_ref().and_then(|b| b.uri.clone()),
        );
        Ok(())
    })
    .await
}

/// Turns cloud saves off for this PC: any stored OAuth account is deleted, whichever
/// provider is picked (Google: the refresh token is revoked first, best effort), the Local folder path is kept for an
/// easy re-pick. Saves stay on this PC and in the cloud; base manifests stay too, so
/// signing in to the same account again resumes without conflicts.
#[tauri::command]
pub async fn cloud_sign_out(app: AppHandle) -> CommandResult<CloudStatusView> {
    run_blocking(move || {
        #[cfg(mobile)]
        let _account_guard = crate::mobile_save_owner::lock_account_mutation();
        let state = app.state::<AppState>();
        #[cfg(mobile)]
        let _change = crate::mobile_save_owner::AccountChangeGuard::begin(&state.cloud);
        let data_root = &state.paths.data_root;
        let provider = cloud_config(data_root).provider;
        // Whatever provider is picked: a Google token left by an earlier pick goes too.
        #[cfg(not(mobile))]
        forget_oauth_account(data_root).map_err(sign_in_removal_error)?;
        #[cfg(mobile)]
        {
            state.cloud.stop_running();
            if !state
                .cloud
                .wait_for_no_job(std::time::Duration::from_secs(15))
            {
                return Err(CommandError::new(
                    "busy",
                    "Wait for the current cloud sync to stop.",
                ));
            }
            let old = crate::mobile_save_owner::selected(data_root)
                .ok()
                .flatten();
            let pending = crate::mobile_save_owner::pending();
            #[cfg(target_os = "ios")]
            {
                if let Some(binding) = old.as_ref().filter(|b| b.provider == CloudProviderId::GoogleDrive) {
                    crate::ios_drive_auth::revoke_account(&app, &binding.id);
                }
                if let Some(binding) =
                    pending.as_ref().filter(|b| b.provider == CloudProviderId::GoogleDrive)
                {
                    crate::ios_drive_auth::revoke_account(&app, &binding.id);
                }
                crate::ios_drive_auth::clear_all_tokens(&app)
                    .map_err(|e| CommandError::new("storage", e.to_string()))?;
            }
            crate::mobile_save_owner::clear_selected(data_root).map_err(sign_in_removal_error)?;
            crate::mobile_local_folder_account::release_if_unused(
                &app,
                &state,
                old.as_ref().and_then(|b| b.uri.clone()),
            );
            crate::mobile_local_folder_account::release_if_unused(
                &app,
                &state,
                pending.as_ref().and_then(|b| b.uri.clone()),
            );
        }
        let off = Value::from(CloudProviderId::Off.as_str());
        set_layer_value(&global_config_path(data_root), "cloud.provider", Some(off))?;
        *lock(&state.cloud.account) = None;
        *state.cloud.status() = CloudStatus::default();
        tracing::info!(target: "cloud_sync", provider = provider.as_str(), "cloud saves signed out");
        emit(&app, CLOUD_STATUS_CHANGED, serde_json::json!({}));
        Ok(current_status(&state))
    })
    .await
}
