//! Google Drive OAuth on iOS (`ASWebAuthenticationSession` + PKCE + Keychain).
//! Pure OAuth helpers live at module top level so desktop `cargo test` exercises
//! them directly via `FakeHttpTransport` without iOS/mobile plugin types.

use cloud_sync::{
    exchange_code, providers::google_drive_account::google_drive_endpoints, random_state,
    refresh_access_token, revoke, ClientCredentials, CloudError, HttpTransport, OAuthEndpoints,
    PkcePair, RequestBudget, SecretString, TokenGrant,
};

const GOOGLE_CLIENT_SUFFIX: &str = ".apps.googleusercontent.com";
const REVERSED_GOOGLE_PREFIX: &str = "com.googleusercontent.apps.";
const REDIRECT_PATH: &str = ":/oauth2redirect";

/// Built-in iOS OAuth client credentials from `NOSTYRA_GOOGLE_IOS_CLIENT_ID`.
/// Never falls back to desktop `NOSTYRA_GOOGLE_CLIENT_ID` / `_SECRET`; iOS
/// public clients never carry a client secret.
pub fn ios_google_credentials() -> Option<ClientCredentials> {
    ios_google_credentials_from(option_env!("NOSTYRA_GOOGLE_IOS_CLIENT_ID"))
}

pub(crate) fn ios_google_credentials_from(raw: Option<&str>) -> Option<ClientCredentials> {
    let client_id = raw?.trim();
    if client_id.is_empty() {
        return None;
    }
    Some(ClientCredentials {
        client_id: client_id.to_owned(),
        client_secret: None,
    })
}

/// Reversed client ID scheme required by Google OAuth on iOS:
/// `<prefix>.apps.googleusercontent.com` → `com.googleusercontent.apps.<prefix>`.
pub fn ios_callback_scheme(client_id: &str) -> Option<String> {
    let prefix = client_id.trim().strip_suffix(GOOGLE_CLIENT_SUFFIX)?;
    if prefix.is_empty() || prefix.contains('/') || prefix.contains(':') {
        return None;
    }
    Some(format!("{REVERSED_GOOGLE_PREFIX}{prefix}"))
}

/// Returns `(callback_scheme, redirect_uri)` for an iOS Google OAuth client ID.
pub fn ios_redirect_uri(client_id: &str) -> Option<(String, String)> {
    let scheme = ios_callback_scheme(client_id)?;
    let redirect_uri = format!("{scheme}{REDIRECT_PATH}");
    Some((scheme, redirect_uri))
}

/// Google Drive OAuth endpoints configured for an iOS public client.
pub fn ios_endpoints(credentials: ClientCredentials) -> OAuthEndpoints {
    google_drive_endpoints(ClientCredentials {
        client_id: credentials.client_id,
        client_secret: None,
    })
}

/// Parameters generated for one interactive `ASWebAuthenticationSession` sign-in.
pub struct AuthorizeRequest {
    pub url: String,
    pub callback_scheme: String,
    pub redirect_uri: String,
    pub state: String,
    pub verifier: SecretString,
}

/// Builds the Google authorization URL with PKCE S256 and random `state`.
pub fn build_authorize_request(
    credentials: &ClientCredentials,
) -> Result<AuthorizeRequest, CloudError> {
    let (callback_scheme, redirect_uri) = ios_redirect_uri(&credentials.client_id)
        .ok_or_else(|| CloudError::Other("Invalid Google iOS OAuth client ID.".into()))?;
    let pkce = PkcePair::generate()
        .map_err(|_| CloudError::Other("Cannot initialize OAuth PKCE.".into()))?;
    let state =
        random_state().map_err(|_| CloudError::Other("Cannot initialize OAuth state.".into()))?;
    let endpoints = ios_endpoints(credentials.clone());
    let url = endpoints.authorization_url(&redirect_uri, &pkce.challenge, &state);
    Ok(AuthorizeRequest {
        url,
        callback_scheme,
        redirect_uri,
        state,
        verifier: pkce.verifier,
    })
}

/// Validates the callback URL's `state` and extracts the single-use `code`.
/// Error messages never include the raw URL or authorization code.
pub fn parse_callback_url(
    callback_url: &str,
    expected_state: &str,
) -> Result<SecretString, CloudError> {
    let without_fragment = callback_url.split('#').next().unwrap_or(callback_url);
    let query = without_fragment
        .split_once('?')
        .map(|(_, q)| q)
        .unwrap_or("");
    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    let mut error: Option<String> = None;
    for pair in query.split('&').filter(|s| !s.is_empty()) {
        let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode_form(raw_k);
        let value = percent_decode_form(raw_v);
        match key.as_str() {
            "code" => code = Some(value),
            "state" => state = Some(value),
            "error" => error = Some(value),
            _ => {}
        }
    }
    if let Some(err_code) = error {
        if err_code == "access_denied" {
            return Err(CloudError::Other("Sign-in cancelled.".into()));
        }
        let safe: String = err_code
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .take(64)
            .collect();
        return Err(CloudError::Other(format!("Google sign-in refused: {safe}")));
    }
    if state.as_deref() != Some(expected_state) {
        return Err(CloudError::Other("OAuth state mismatch.".into()));
    }
    let code = code
        .filter(|c| !c.is_empty())
        .ok_or_else(|| CloudError::Other("Missing authorization code.".into()))?;
    Ok(SecretString::new(code))
}

fn percent_decode_form(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Validates callback state and exchanges the authorization code (no client secret).
pub fn exchange_callback(
    transport: &dyn HttpTransport,
    credentials: ClientCredentials,
    callback_url: &str,
    expected_state: &str,
    verifier: &SecretString,
    redirect_uri: &str,
) -> Result<TokenGrant, CloudError> {
    let code = parse_callback_url(callback_url, expected_state)?;
    let endpoints = ios_endpoints(credentials);
    exchange_code(transport, &endpoints, &code, verifier, redirect_uri)
}

/// Refreshes an access token using the iOS client ID (no client secret).
pub fn refresh_ios_token(
    transport: &dyn HttpTransport,
    credentials: ClientCredentials,
    refresh_token: &SecretString,
    budget: RequestBudget,
) -> Result<TokenGrant, CloudError> {
    let endpoints = ios_endpoints(credentials);
    refresh_access_token(transport, &endpoints, refresh_token, budget)
}

/// Best-effort revocation of an iOS refresh token.
pub fn revoke_ios_token(
    transport: &dyn HttpTransport,
    credentials: ClientCredentials,
    refresh_token: &SecretString,
) -> Result<(), CloudError> {
    let endpoints = ios_endpoints(credentials);
    revoke(transport, &endpoints, refresh_token)
}

#[cfg(target_os = "ios")]
pub use ios::*;

#[cfg(target_os = "ios")]
mod ios {
    use super::*;
    use std::path::Path;

    use cloud_sync::providers::google_drive_account::verify_google_account;
    use config_layers::CloudProviderId;
    use serde::{Deserialize, Serialize};
    use tauri::{plugin::PluginHandle, AppHandle, Manager};

    use crate::cloud_provider_factory::AccountState;
    use crate::mobile_drive_account::{self, SignInFailure};
    use crate::mobile_save_owner as saves;

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct WebAuthArgs<'a> {
        url: &'a str,
        callback_scheme: &'a str,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct WebAuthReply {
        callback_url: Option<String>,
        #[serde(default)]
        cancelled: bool,
    }

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct SaveTokenArgs<'a> {
        account_id: &'a str,
        token: &'a str,
    }

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct AccountIdArgs<'a> {
        account_id: &'a str,
    }

    #[derive(Deserialize)]
    struct LoadTokenReply {
        token: Option<String>,
    }

    fn plugin(app: &AppHandle) -> Result<tauri::State<'_, PluginHandle<tauri::Wry>>, CloudError> {
        app.try_state::<PluginHandle<tauri::Wry>>()
            .ok_or_else(|| CloudError::Other("iOS auth plugin unavailable.".into()))
    }

    fn save_drive_token(
        app: &AppHandle,
        account_id: &str,
        token: &SecretString,
    ) -> Result<(), CloudError> {
        let _: serde_json::Value = plugin(app)?
            .run_mobile_plugin(
                "saveDriveToken",
                SaveTokenArgs {
                    account_id,
                    token: token.expose(),
                },
            )
            .map_err(|_| {
                CloudError::Other("Cannot store Google Drive token in Keychain.".into())
            })?;
        Ok(())
    }

    fn load_drive_token(
        app: &AppHandle,
        account_id: &str,
    ) -> Result<Option<SecretString>, CloudError> {
        let reply: LoadTokenReply = plugin(app)?
            .run_mobile_plugin("loadDriveToken", AccountIdArgs { account_id })
            .map_err(|_| CloudError::AuthExpired)?;
        Ok(reply.token.filter(|t| !t.is_empty()).map(SecretString::new))
    }

    // Synchronize Keychain writes from a late, timed-out refresh with sign-out.
    static TOKEN_MUTATION: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn prune_tokens(app: &AppHandle, accounts: Vec<String>) -> Result<(), CloudError> {
        let _guard = crate::app_state::lock(&TOKEN_MUTATION);
        plugin(app)?
            .run_mobile_plugin::<serde_json::Value>(
                "pruneDriveTokens",
                serde_json::json!({ "accounts": accounts }),
            )
            .map_err(|_| {
                CloudError::Other("Cannot remove Google Drive tokens. Try again.".into())
            })?;
        Ok(())
    }

    /// Called with account mutations locked. Never prune on a binding read error.
    pub fn recover_tokens(app: &AppHandle, root: &Path) -> Result<(), CloudError> {
        let keep = saves::selected(root)?
            .into_iter()
            .chain(saves::pending())
            .filter(|binding| binding.provider == CloudProviderId::GoogleDrive)
            .map(|binding| binding.id)
            .collect();
        prune_tokens(app, keep)
    }

    /// Interactive sign-in via `ASWebAuthenticationSession` + PKCE.
    pub fn sign_in(
        app: &AppHandle,
        state: &crate::app_state::AppState,
    ) -> Result<(), SignInFailure> {
        let credentials = ios_google_credentials().ok_or_else(|| {
            CloudError::Other(
                "Google Drive sign-in is missing its OAuth client configuration.".into(),
            )
        })?;
        let transport = crate::cloud_google_drive_account::cloud_http_transport();
        let saved_id = std::cell::RefCell::new(None::<String>);
        let result = mobile_drive_account::sign_in_with(
            state,
            || {
                let req = build_authorize_request(&credentials)?;
                let reply: WebAuthReply = plugin(app)?
                    .run_mobile_plugin(
                        "webAuthenticate",
                        WebAuthArgs {
                            url: &req.url,
                            callback_scheme: &req.callback_scheme,
                        },
                    )
                    .map_err(|_| CloudError::Other("Google sign-in failed.".into()))?;
                if reply.cancelled {
                    return Err(CloudError::Other("Sign-in cancelled.".into()));
                }
                let callback_url = reply
                    .callback_url
                    .ok_or_else(|| CloudError::Other("Sign-in cancelled.".into()))?;
                let grant = exchange_callback(
                    transport.as_ref(),
                    credentials.clone(),
                    &callback_url,
                    &req.state,
                    &req.verifier,
                    &req.redirect_uri,
                )?;
                let refresh = grant.refresh_token.ok_or(CloudError::AuthExpired)?;
                Ok((grant.access_token, refresh))
            },
            |account_id, refresh| {
                save_drive_token(app, account_id, &refresh)?;
                *saved_id.borrow_mut() = Some(account_id.to_owned());
                Ok(())
            },
        );
        if matches!(result, Err(SignInFailure::Cloud(_))) {
            if let Some(account_id) = saved_id.into_inner() {
                if let Err(err) = clear_token_if_unused(app, &state.paths.data_root, &account_id) {
                    tracing::warn!(target: "cloud_sync", %err, "cannot clean up token after Drive sign-in failure");
                }
            }
        }
        result
    }

    /// Confirms switching saves to a pending Google Drive account by verifying
    /// the stored refresh token in Keychain.
    pub fn confirm_change(
        app: &AppHandle,
        state: &crate::app_state::AppState,
    ) -> Result<(), CloudError> {
        let credentials = ios_google_credentials().ok_or(CloudError::AuthExpired)?;
        let transport = crate::cloud_google_drive_account::cloud_http_transport();
        mobile_drive_account::confirm_change_with(state, |binding| {
            let refresh = load_drive_token(app, &binding.id)?.ok_or(CloudError::AuthExpired)?;
            let grant = refresh_ios_token(
                transport.as_ref(),
                credentials.clone(),
                &refresh,
                RequestBudget::BACKGROUND,
            )?;
            if let Some(rotated) = grant.refresh_token.filter(|new| *new != refresh) {
                let _ = save_drive_token(app, &binding.id, &rotated);
            }
            Ok(grant.access_token)
        })
    }

    /// Returns the ready Google Drive account backed by Keychain refresh tokens.
    pub fn account(root: &Path) -> AccountState {
        let Some(credentials) = ios_google_credentials() else {
            return AccountState::Unavailable(CloudProviderId::GoogleDrive);
        };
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
        let creds_for_source = credentials.clone();
        let in_flight = crate::mobile_token_budget::process_limiter();
        let source = Box::new(move |budget, _invalidated: Option<&SecretString>| {
            let app = app.clone();
            let transport = token_transport.clone();
            let account_id = account_id.clone();
            let credentials = creds_for_source.clone();
            crate::mobile_token_budget::run(&in_flight, budget, move |cancelled| {
                let refresh =
                    load_drive_token(&app, &account_id)?.ok_or(CloudError::AuthExpired)?;
                if cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                    return Err(CloudError::Offline);
                }
                let grant = refresh_ios_token(transport.as_ref(), credentials, &refresh, budget)?;
                if let Some(rotated) = grant.refresh_token.filter(|new| *new != refresh) {
                    let _guard = crate::app_state::lock(&TOKEN_MUTATION);
                    if cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                        return Err(CloudError::Offline);
                    }
                    save_drive_token(&app, &account_id, &rotated)?;
                }
                if cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                    return Err(CloudError::Offline);
                }
                verify_google_account(transport.as_ref(), &grant.access_token, &account_id)?;
                Ok(grant.access_token)
            })
        });
        let endpoints = ios_endpoints(credentials);
        mobile_drive_account::build_account(binding, endpoints, transport, source)
    }

    pub fn clear_all_tokens(app: &AppHandle) -> Result<(), CloudError> {
        prune_tokens(app, vec![])
    }

    /// Remote revocation is best effort. Local deletion must succeed separately.
    pub fn revoke_account(app: &AppHandle, account_id: &str) {
        if let (Some(credentials), Ok(Some(refresh))) =
            (ios_google_credentials(), load_drive_token(app, account_id))
        {
            let transport = crate::cloud_google_drive_account::cloud_http_transport();
            if let Err(err) = revoke_ios_token(transport.as_ref(), credentials, &refresh) {
                tracing::debug!(target: "cloud_sync", %err, "Google Drive token revoke failed");
            }
        }
    }

    /// Clears a Keychain token if it does not belong to the active selected account.
    pub fn clear_token_if_unused(
        app: &AppHandle,
        root: &Path,
        account_id: &str,
    ) -> Result<(), CloudError> {
        let active = saves::selected(root)?
            .filter(|b| b.provider == CloudProviderId::GoogleDrive)
            .map(|b| b.id);
        if active.as_deref() != Some(account_id) {
            let _guard = crate::app_state::lock(&TOKEN_MUTATION);
            plugin(app)?
                .run_mobile_plugin::<serde_json::Value>(
                    "clearDriveToken",
                    AccountIdArgs { account_id },
                )
                .map_err(|_| CloudError::Other("Cannot remove Google Drive token.".into()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "ios_drive_auth_tests.rs"]
mod tests;
