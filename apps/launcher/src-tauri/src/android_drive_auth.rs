//! Google Play services authorization, called from native Rust only.

use std::{
    io,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, OnceLock},
    time::{Duration, Instant},
};

use cloud_sync::{AccessToken, CloudError, SecretString};
use serde::{Deserialize, Serialize};
use tauri::{plugin::PluginHandle, Manager, Runtime};

use crate::cloud_provider_factory::{AccountState, CloudAccount};
use cloud_sync::{
    account_key,
    providers::{
        google_drive_account::{
            fetch_google_account_strict, google_drive_endpoints, verify_google_account,
        },
        google_drive_provider::GoogleDriveProvider,
    },
    ClientCredentials, OAuthSession,
};
use config_layers::{global_config_path, set_layer_value, CloudProviderId, Value};

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
static ACCOUNT_MUTATION: Mutex<()> = Mutex::new(());
static PENDING_ACCOUNT: Mutex<Option<AccountBinding>> = Mutex::new(None);
static SWITCH_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RECOVERY_LOCK: Mutex<()> = Mutex::new(());
pub fn lock_account_mutation() -> MutexGuard<'static, ()> {
    ACCOUNT_MUTATION
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

pub struct AccountChangeGuard<'a>(&'a crate::cloud_sync_state::CloudSyncState);
impl<'a> AccountChangeGuard<'a> {
    pub fn begin(cloud: &'a crate::cloud_sync_state::CloudSyncState) -> Self {
        let _job = cloud.lock_job();
        cloud
            .account_changing
            .store(true, std::sync::atomic::Ordering::SeqCst);
        Self(cloud)
    }
}
impl Drop for AccountChangeGuard<'_> {
    fn drop(&mut self) {
        self.0
            .account_changing
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.0.job_changed.notify_all();
    }
}
pub fn set_app(app: &tauri::AppHandle) {
    let _ = APP.set(app.clone());
}

#[derive(Clone, Serialize, Deserialize)]
struct AccountBinding {
    id: String,
    email: String,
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

fn account_path(root: &Path) -> std::path::PathBuf {
    root.join("cloud/android-account.json")
}
fn owner_path(root: &Path) -> std::path::PathBuf {
    root.join("cloud/android-owner.json")
}

fn load_binding(path: &Path) -> Result<Option<AccountBinding>, CloudError> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| CloudError::AuthExpired),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(CloudError::AuthExpired),
    }
}

fn store_binding(path: &Path, binding: &AccountBinding) -> Result<(), CloudError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|_| CloudError::AuthExpired)?;
    }
    let bytes = serde_json::to_vec(binding).map_err(|_| CloudError::AuthExpired)?;
    config_layers::write_atomically(path, &bytes).map_err(|_| CloudError::AuthExpired)?;
    let parent = path.parent().ok_or(CloudError::AuthExpired)?;
    std::fs::File::open(parent)
        .and_then(|file| file.sync_all())
        .map_err(|_| CloudError::AuthExpired)
}

fn recover_switch(root: &Path) -> Result<(), CloudError> {
    let _guard = RECOVERY_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if SWITCH_ACTIVE.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(CloudError::Offline);
    }
    let journal =
        crate::android_account_saves::read_switch(root).map_err(|_| CloudError::AuthExpired)?;
    let Some(journal) = journal else {
        return Ok(());
    };
    let owner = load_binding(&owner_path(root))?.ok_or(CloudError::AuthExpired)?;
    let key = account_key(CloudProviderId::GoogleDrive.as_str(), &owner.id);
    if key == journal.next && journal.prepared {
        store_binding(&account_path(root), &owner)?;
        set_layer_value(
            &global_config_path(root),
            "cloud.provider",
            Some(Value::from("google_drive")),
        )
        .map_err(|_| CloudError::AuthExpired)?;
    }
    crate::android_account_saves::recover_switch(root, &key).map_err(|_| CloudError::AuthExpired)
}

/// Bind a Drive identity, requiring confirmation before assigning saves to a
/// different account.
pub fn sign_in(app: &tauri::AppHandle, root: &Path) -> Result<(), SignInFailure> {
    recover_switch(root)?;
    *PENDING_ACCOUNT
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = None;
    let token = authorize(app, None, true)?;
    let transport = crate::cloud_google_drive_account::cloud_http_transport();
    let identity = fetch_google_account_strict(transport.as_ref(), &token)?;
    let binding = AccountBinding {
        id: identity.account_id,
        email: identity.account_label,
    };
    if load_binding(&owner_path(root))?.is_some_and(|owner| owner.id != binding.id) {
        let email = binding.email.clone();
        *PENDING_ACCOUNT
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(binding);
        return Err(SignInFailure::Confirmation(email));
    }
    store_selected(root, &binding)?;
    Ok(())
}

pub fn owner_key(root: &Path) -> Result<Option<String>, CloudError> {
    recover_switch(root)?;
    Ok(load_binding(&owner_path(root))?
        .map(|binding| account_key(CloudProviderId::GoogleDrive.as_str(), &binding.id)))
}

/// Called with the session lock held and cloud jobs stopped.
pub fn confirm_change(
    app: &tauri::AppHandle,
    state: &crate::app_state::AppState,
) -> Result<(), CloudError> {
    let binding = PENDING_ACCOUNT
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
        .ok_or(CloudError::AuthExpired)?;
    let token = authorize(app, Some(&binding.email), false)?;
    let transport = crate::cloud_google_drive_account::cloud_http_transport();
    verify_google_account(transport.as_ref(), &token, &binding.id)?;
    let root = &state.paths.data_root;
    let previous = owner_key(root)?.ok_or(CloudError::AuthExpired)?;
    struct ActiveSwitch;
    impl Drop for ActiveSwitch {
        fn drop(&mut self) {
            SWITCH_ACTIVE.store(false, std::sync::atomic::Ordering::SeqCst);
        }
    }
    SWITCH_ACTIVE.store(true, std::sync::atomic::Ordering::SeqCst);
    let _active_switch = ActiveSwitch;
    let next = account_key(CloudProviderId::GoogleDrive.as_str(), &binding.id);
    crate::android_account_saves::begin_switch(root, &previous, &next)
        .map_err(|_| CloudError::Other("Cannot prepare account switch".into()))?;
    let games = storage_db::list_games(&state.db(), &storage_db::GameListQuery::default())
        .map_err(|_| CloudError::Other("Cannot list games for account switching".into()))?;
    for game in games {
        if ![
            system_catalog::NES.id,
            system_catalog::SNES.id,
            system_catalog::GBA.id,
        ]
        .contains(&game.platform_id.as_str())
        {
            continue;
        }
        let mut target = crate::commands::game_data_target::GameDataTarget::from_game(&game);
        target.missing = false;
        let units = crate::cloud_unit_guard::game_sync_units(root, &target)
            .map_err(|_| CloudError::Other("Cannot locate game save".into()))?;
        for unit in units {
            crate::android_account_saves::stage(root, &previous, &unit).map_err(|_| {
                CloudError::Other("Cannot preserve local saves before switching account".into())
            })?;
        }
    }
    crate::android_account_saves::mark_prepared(root).map_err(|_| CloudError::AuthExpired)?;
    store_selected(root, &binding)?;
    crate::android_account_saves::recover_switch(root, &next)
        .map_err(|_| CloudError::AuthExpired)?;
    *PENDING_ACCOUNT
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = None;
    Ok(())
}

fn store_selected(root: &Path, binding: &AccountBinding) -> Result<(), CloudError> {
    store_binding(&owner_path(root), binding)?;
    store_binding(&account_path(root), binding)?;
    set_layer_value(
        &global_config_path(root),
        "cloud.provider",
        Some(Value::from("google_drive")),
    )
    .map_err(|_| CloudError::AuthExpired)?;
    Ok(())
}

pub fn sign_out(root: &Path) -> std::io::Result<()> {
    recover_switch(root).map_err(io::Error::other)?;
    *PENDING_ACCOUNT
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = None;
    match std::fs::remove_file(account_path(root)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub fn account(root: &Path) -> AccountState {
    if recover_switch(root).is_err() {
        return AccountState::NeedsSignIn("Finish switching accounts before syncing.");
    }
    let Some(app) = APP.get().cloned() else {
        return AccountState::NeedsSignIn("Drive is not ready.");
    };
    let binding = match load_binding(&account_path(root)) {
        Ok(Some(binding)) => binding,
        _ => return AccountState::NeedsSignIn("Sign in to Google Drive."),
    };
    if !matches!(load_binding(&owner_path(root)), Ok(Some(owner)) if owner.id == binding.id) {
        return AccountState::NeedsSignIn("Reconnect Google Drive to finish switching accounts.");
    }
    let transport = crate::cloud_google_drive_account::cloud_http_transport();
    let token_transport = transport.clone();
    let account_id = binding.id.clone();
    let email = binding.email.clone();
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
        account_key: account_key(CloudProviderId::GoogleDrive.as_str(), &binding.id),
        label: binding.email.clone(),
        provider: Arc::new(GoogleDriveProvider::new(session, binding.email)),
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
            let handle = api.register_android_plugin("org.nostyra.launcher", "DriveAuthPlugin")?;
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
