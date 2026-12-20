//! Shared mobile Google Drive account binding (Android & iOS).
//! Platform modules (`android_drive_auth`, `ios_drive_auth`) handle authorization
//! and token storage; this module handles ownership, confirmation, and provider assembly.

use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

use cloud_sync::{
    providers::{
        google_drive_account::{fetch_google_account_strict, verify_google_account},
        google_drive_provider::GoogleDriveProvider,
    },
    AccessToken, CloudError, HttpTransport, OAuthEndpoints, OAuthSession, PlatformTokenSource,
};
use config_layers::CloudProviderId;

use crate::cloud_provider_factory::{AccountState, CloudAccount};
use crate::mobile_save_owner::{self as saves, Adoption, OwnerBinding};

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

pub fn set_app(app: &tauri::AppHandle) {
    let _ = APP.set(app.clone());
}

pub fn app() -> Option<tauri::AppHandle> {
    APP.get().cloned()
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

/// Bind a verified Google Drive identity, requiring confirmation before assigning
/// saves to a different account.
pub fn bind_identity(
    state: &crate::app_state::AppState,
    account_id: String,
    account_label: String,
) -> Result<(), SignInFailure> {
    let root = &state.paths.data_root;
    let binding = OwnerBinding {
        provider: CloudProviderId::GoogleDrive,
        id: account_id,
        label: account_label,
        uri: None,
    };
    let session = crate::app_state::lock(&state.session);
    let label = binding.label.clone();
    match saves::adopt(root, &state.db(), session.is_some(), binding)? {
        Adoption::Selected => Ok(()),
        Adoption::NeedsConfirmation => Err(SignInFailure::Confirmation(label)),
    }
}

/// Shared sign-in flow: recover any interrupted switch, authorize via the platform,
/// fetch strict Google identity, persist any platform token via `on_identity`, and bind.
pub fn sign_in_with<T>(
    state: &crate::app_state::AppState,
    authorize: impl FnOnce() -> Result<(AccessToken, T), CloudError>,
    on_identity: impl FnOnce(&str, T) -> Result<(), CloudError>,
) -> Result<(), SignInFailure> {
    let root = &state.paths.data_root;
    saves::recover_switch(root)?;
    saves::clear_pending();
    let (token, extra) = authorize()?;
    let transport = crate::cloud_google_drive_account::cloud_http_transport();
    let identity = fetch_google_account_strict(transport.as_ref(), &token)?;
    on_identity(&identity.account_id, extra)?;
    bind_identity(state, identity.account_id, identity.account_label)
}

/// Called with the session lock held and cloud jobs stopped.
pub fn confirm_change_with(
    state: &crate::app_state::AppState,
    authorize: impl FnOnce(&OwnerBinding) -> Result<AccessToken, CloudError>,
) -> Result<(), CloudError> {
    let binding = saves::pending()
        .filter(|b| b.provider == CloudProviderId::GoogleDrive)
        .ok_or(CloudError::AuthExpired)?;
    let token = authorize(&binding)?;
    let transport = crate::cloud_google_drive_account::cloud_http_transport();
    verify_google_account(transport.as_ref(), &token, &binding.id)?;
    saves::confirm_switch(&state.paths.data_root, &state.db())?;
    Ok(())
}

/// Validate that the selected account is Google Drive and matches the current save owner.
pub fn ready_binding(root: &Path) -> Result<OwnerBinding, AccountState> {
    if saves::recover_switch(root).is_err() {
        return Err(AccountState::NeedsSignIn(
            "Finish switching accounts before syncing.",
        ));
    }
    let binding = match saves::selected(root) {
        Ok(Some(binding)) if binding.provider == CloudProviderId::GoogleDrive => binding,
        _ => return Err(AccountState::NeedsSignIn("Sign in to Google Drive.")),
    };
    if !matches!(saves::owner(root), Ok(Some(owner)) if owner.key() == binding.key()) {
        return Err(AccountState::NeedsSignIn(
            "Reconnect Google Drive to finish switching accounts.",
        ));
    }
    Ok(binding)
}

/// Assemble a `CloudAccount` backed by `GoogleDriveProvider` and a platform token source.
pub fn build_account(
    binding: OwnerBinding,
    endpoints: OAuthEndpoints,
    transport: Arc<dyn HttpTransport>,
    source: PlatformTokenSource,
) -> AccountState {
    let session = OAuthSession::with_platform_token_source(endpoints, transport, source);
    AccountState::Ready(CloudAccount {
        account_key: binding.key(),
        label: binding.label.clone(),
        provider: Arc::new(GoogleDriveProvider::new(session, binding.label)),
    })
}
