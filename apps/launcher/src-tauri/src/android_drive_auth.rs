//! Google Play services authorization, called from native Rust only.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use cloud_sync::{
    providers::google_drive_account::{google_drive_endpoints, verify_google_account},
    AccessToken, ClientCredentials, CloudError, SecretString,
};
use serde::{Deserialize, Serialize};
use tauri::{plugin::PluginHandle, Manager, Runtime};

use crate::cloud_provider_factory::AccountState;
use crate::mobile_drive_account::{self, SignInFailure};

/// Bind a Drive identity, requiring confirmation before assigning saves to a
/// different account.
pub fn sign_in(
    app: &tauri::AppHandle,
    state: &crate::app_state::AppState,
) -> Result<(), SignInFailure> {
    mobile_drive_account::sign_in_with(
        state,
        || Ok((authorize(app, None, true)?, ())),
        |_, ()| Ok(()),
    )
}

/// Called with the session lock held and cloud jobs stopped.
pub fn confirm_change(
    app: &tauri::AppHandle,
    state: &crate::app_state::AppState,
) -> Result<(), CloudError> {
    mobile_drive_account::confirm_change_with(state, |binding| {
        authorize(app, Some(&binding.label), false)
    })
}

pub fn account(root: &Path) -> AccountState {
    let binding = match mobile_drive_account::ready_binding(root) {
        Ok(binding) => binding,
        Err(state) => return state,
    };
    let Some(app) = mobile_drive_account::app() else {
        return AccountState::NeedsSignIn("Drive is not ready.");
    };
    let transport = crate::cloud_google_drive_account::cloud_http_transport();
    let token_transport = transport.clone();
    let account_id = binding.id.clone();
    let email = binding.label.clone();
    let in_flight = crate::mobile_token_budget::process_limiter();
    let source = Box::new(move |budget, invalidated: Option<&SecretString>| {
        let app = app.clone();
        let email = email.clone();
        let transport = token_transport.clone();
        let account_id = account_id.clone();
        let invalidated = invalidated.cloned();
        crate::mobile_token_budget::run(&in_flight, budget, move |cancelled| {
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
    mobile_drive_account::build_account(binding, endpoints, transport, source)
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
