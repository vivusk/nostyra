//! Google Play services authorization, called from native Rust only.

use std::{
    path::Path,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use cloud_sync::{AccessToken, CloudError, SecretString};
use serde::{Deserialize, Serialize};
use tauri::{plugin::PluginHandle, Manager, Runtime};

use crate::android_save_owner::{self as saves, Adoption, OwnerBinding};
use crate::cloud_provider_factory::{AccountState, CloudAccount};
use cloud_sync::{
    providers::{
        google_drive_account::{
            fetch_google_account_strict, google_drive_endpoints, verify_google_account,
        },
        google_drive_provider::GoogleDriveProvider,
    },
    ClientCredentials, OAuthSession,
};
use config_layers::CloudProviderId;

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
pub fn set_app(app: &tauri::AppHandle) {
    let _ = APP.set(app.clone());
}

pub enum SignInFailure {
    Cloud(CloudError),
    Confirmation(String),
}
impl From<CloudError> for SignInFailure {
    fn from(error: CloudError) -> Self {
        Self::Cloud(error)
    }
}

/// Bind a Drive identity, requiring confirmation before assigning saves to a
/// different account.
pub fn sign_in(
    app: &tauri::AppHandle,
    state: &crate::app_state::AppState,
) -> Result<(), SignInFailure> {
    let root = &state.paths.data_root;
    saves::recover_switch(root)?;
    saves::clear_pending();
    let token = authorize(app, None, true)?;
    let transport = crate::cloud_google_drive_account::cloud_http_transport();
    let identity = fetch_google_account_strict(transport.as_ref(), &token)?;

    let binding = OwnerBinding {
        provider: CloudProviderId::GoogleDrive,
        id: identity.account_id,
        label: identity.account_label,
        uri: None,
    };
    let session = crate::app_state::lock(&state.session);
    let label = binding.label.clone();
    match saves::adopt(root, &state.db(), session.is_some(), binding)? {
        Adoption::Selected => Ok(()),
        Adoption::NeedsConfirmation => Err(SignInFailure::Confirmation(label)),
    }
}

/// Called with the session lock held and cloud jobs stopped.
pub fn confirm_change(
    app: &tauri::AppHandle,
    state: &crate::app_state::AppState,
) -> Result<(), CloudError> {
    let binding = saves::pending()
        .filter(|b| b.provider == CloudProviderId::GoogleDrive)
        .ok_or(CloudError::AuthExpired)?;
    let token = authorize(app, Some(&binding.label), false)?;
    let transport = crate::cloud_google_drive_account::cloud_http_transport();
    verify_google_account(transport.as_ref(), &token, &binding.id)?;
    saves::confirm_switch(&state.paths.data_root, &state.db())?;
    Ok(())
}

pub fn account(root: &Path) -> AccountState {
    if saves::recover_switch(root).is_err() {
        return AccountState::NeedsSignIn("Finish switching accounts before syncing.");
    }
    let Some(app) = APP.get().cloned() else {
        return AccountState::NeedsSignIn("Drive is not ready.");
    };
    let binding = match saves::selected(root) {
        Ok(Some(binding)) if binding.provider == CloudProviderId::GoogleDrive => binding,
        _ => return AccountState::NeedsSignIn("Sign in to Google Drive."),
    };
    if !matches!(saves::owner(root), Ok(Some(owner)) if owner.key() == binding.key()) {
        return AccountState::NeedsSignIn("Reconnect Google Drive to finish switching accounts.");
    }
    let transport = crate::cloud_google_drive_account::cloud_http_transport();
    let token_transport = transport.clone();
    let account_id = binding.id.clone();
    let email = binding.label.clone();
    let in_flight = crate::android_token_budget::process_limiter();
    let source = Box::new(move |budget, invalidated: Option<&SecretString>| {
        let app = app.clone();
        let email = email.clone();
        let transport = token_transport.clone();
        let account_id = account_id.clone();
        let invalidated = invalidated.cloned();
        crate::android_token_budget::run(&in_flight, budget, move |cancelled| {
            if let Some(token) = invalidated {
                let handle = app.state::<DriveAuth<tauri::Wry>>();
                let _: serde_json::Value = handle
                    .0
                    .run_mobile_plugin(
                        "clearToken",
                        ClearToken {
                            token: token.expose(),
                        },
                    )
                    .map_err(|_| CloudError::AuthExpired)?;
            }
            if cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(CloudError::Offline);
            }
            let token = authorize(&app, Some(&email), false)?;
            if cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(CloudError::Offline);
            }
            verify_google_account(transport.as_ref(), &token, &account_id)?;
            Ok(token)
        })
    });
    let endpoints = google_drive_endpoints(ClientCredentials {
        client_id: String::new(),
        client_secret: None,
    });
    let session = OAuthSession::with_platform_token_source(endpoints, transport, source);
    AccountState::Ready(CloudAccount {
        account_key: binding.key(),
        label: binding.label.clone(),
        provider: Arc::new(GoogleDriveProvider::new(session, binding.label)),
    })
}

struct DriveAuth<R: Runtime>(PluginHandle<R>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Authorize<'a> {
    account_name: Option<&'a str>,
    interactive: bool,
}

#[derive(Serialize)]
struct ClearToken<'a> {
    token: &'a str,
}

#[derive(Deserialize)]
struct TokenReply {
    token: String,
}

pub fn init<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("drive-auth")
        .setup(|app, api| {
            let handle = api.register_android_plugin("com.nostyra.launcher", "DriveAuthPlugin")?;
            app.manage(DriveAuth(handle));
            Ok(())
        })
        .build()
}

/// Called from a blocking worker. A short local lifetime makes the provider
/// re-authorize well before Google's access token expires.
pub fn authorize(
    app: &tauri::AppHandle,
    account_name: Option<&str>,
    interactive: bool,
) -> Result<AccessToken, CloudError> {
    let handle = app.state::<DriveAuth<tauri::Wry>>();
    let reply: TokenReply = handle
        .0
        .run_mobile_plugin(
            "authorize",
            Authorize {
                account_name,
                interactive,
            },
        )
        .map_err(|_| CloudError::AuthExpired)?;
    if reply.token.is_empty() {
        return Err(CloudError::AuthExpired);
    }
    Ok(AccessToken {
        value: SecretString::new(reply.token),
        expires_at: Instant::now() + Duration::from_secs(300),
    })
}
