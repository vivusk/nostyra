//! Provider id (`[cloud] provider`) → storage implementation, built lazily from the
//! config (+ the stored sign-in) and cached in `CloudSyncState::account` until the
//! config or the signed-in account changes. Local folder and Google Drive (when a
//! client id is configured); OneDrive / Dropbox answer `Unavailable` until their
//! phases (05–06) land.

use std::path::Path;
#[cfg(any(not(target_os = "ios"), test))]
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(any(not(target_os = "ios"), test))]
use cloud_sync::providers::local_folder_provider::LocalFolderProvider;
use cloud_sync::{account_key, CloudStorageProvider, SyncScope};
#[cfg(any(not(target_os = "ios"), test))]
use cloud_sync::{local_folder_account_id, ClientCredentials};
use config_layers::{
    global_config_path, resolve_layers_with_warnings, CloudConfig, CloudProviderId,
};

use crate::app_state::lock;
#[cfg(any(not(target_os = "ios"), test))]
use crate::cloud_google_drive_account::{
    cloud_http_transport, google_account_id, google_credentials, google_drive_account,
};
use crate::cloud_sync_state::CloudSyncState;

/// A usable sync account.
#[derive(Clone)]
pub struct CloudAccount {
    pub provider: Arc<dyn CloudStorageProvider>,
    /// `<provider>-<16 hex>`: names `<data>/cloud/base/<account key>/`.
    pub account_key: String,
    /// Shown in Settings (folder path, e-mail…).
    pub label: String,
}

impl std::fmt::Debug for CloudAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudAccount")
            .field("account_key", &self.account_key)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// The account for the current config and why there is none.
#[derive(Debug, Clone)]
pub enum AccountState {
    /// Cloud saves off.
    Off,
    Ready(CloudAccount),
    /// Configured but not usable: sign in again / choose a reachable folder.
    NeedsSignIn(&'static str),
    /// The provider is not built into this version (no client id / phases 05–06).
    Unavailable(CloudProviderId),
}

/// Cache entry: the config it was built from + the account.
#[derive(Debug, Clone)]
pub struct CachedAccount {
    key: (CloudProviderId, String),
    account: CloudAccount,
}

/// The global `[cloud]` section.
pub fn cloud_config(data_root: &Path) -> CloudConfig {
    let global = global_config_path(data_root);
    resolve_layers_with_warnings(&[global.as_path()], None)
        .0
        .cloud
}

/// The scope the user's toggles give (per-file cap built in).
pub fn sync_scope(config: &CloudConfig) -> SyncScope {
    SyncScope {
        sync_states: cfg!(mobile) || config.sync_states,
        android: cfg!(mobile),
        ..SyncScope::default()
    }
}

/// `scope` for one unit. The core choices are the same few files on every device. For a game
/// on a phone it depends on the cores the app ships for the system, never on the one chosen
/// now: choosing another core must not hide files from the sync. States that are too large
/// for a phone's connection stay on the device (`SaveStateQuality::TooLarge`).
pub fn scope_for_unit(mut scope: SyncScope, unit: &cloud_sync::SyncUnit) -> SyncScope {
    if unit.is_core_choices() {
        return SyncScope {
            only_small_json: true,
            android: false,
            ..scope
        };
    }
    if scope.android {
        let system = match unit {
            cloud_sync::SyncUnit::Game { system, .. } => Some(system.as_str()),
            _ => None,
        };
        let shipped = system.map(crate::mobile_platform_catalog::mobile_cores_for_system);
        let shipped = shipped.unwrap_or_default();
        let is_ours =
            |core: &system_catalog::CoreSpec| core.source == system_catalog::CoreSource::Bundled;
        let states_fit = |core: &system_catalog::CoreSpec| {
            core.savestates != system_catalog::SaveStateQuality::TooLarge
        };
        // `slotN.*` are the standard core's.
        scope.sync_states &= shipped.iter().any(|core| {
            !is_ours(core) && system_catalog::mobile_core_shares_states(core.id) && states_fit(core)
        });
        scope.own_core_states = shipped.iter().any(|core| is_ours(core) && states_fit(core));
    }
    scope
}

/// Desktop sync supports every system. Android syncs the systems it can play.
pub fn syncs_system(provider: CloudProviderId, system: &str) -> bool {
    syncs_system_on_platform(provider, system, cfg!(mobile))
}

pub(crate) fn syncs_system_on_platform(
    _provider: CloudProviderId,
    system: &str,
    android: bool,
) -> bool {
    !android || crate::mobile_platform_catalog::plays_on_mobile(system)
}

/// The account for `config`, reusing the cached provider while the config and the
/// signed-in account did not change. A Local folder counts as signed in when it is
/// configured and reachable; Google Drive when `account.json` + the token file exist.
pub fn current_account(
    data_root: &Path,
    cloud: &CloudSyncState,
    config: &CloudConfig,
) -> AccountState {
    #[cfg(target_os = "android")]
    if config.provider == CloudProviderId::GoogleDrive {
        return crate::android_drive_auth::account(data_root);
    }
    #[cfg(target_os = "ios")]
    if config.provider == CloudProviderId::GoogleDrive {
        return crate::ios_drive_auth::account(data_root);
    }
    #[cfg(mobile)]
    if config.provider == CloudProviderId::LocalFolder {
        return crate::mobile_local_folder_account::account(
            data_root,
            cloud,
            &config.local_folder,
            true,
        );
    }
    #[cfg(target_os = "ios")]
    {
        match config.provider {
            CloudProviderId::Off => forget(cloud, AccountState::Off),
            other => forget(cloud, AccountState::Unavailable(other)),
        }
    }
    #[cfg(not(target_os = "ios"))]
    current_account_with(data_root, cloud, config, google_credentials)
}

/// [`current_account`] with injected Google credentials (tests).
#[cfg(any(not(target_os = "ios"), test))]
pub fn current_account_with(
    data_root: &Path,
    cloud: &CloudSyncState,
    config: &CloudConfig,
    google: impl FnOnce() -> Option<ClientCredentials>,
) -> AccountState {
    let google = match config.provider {
        CloudProviderId::GoogleDrive => match google() {
            Some(credentials) => Some(credentials),
            None => return forget(cloud, AccountState::Unavailable(config.provider)),
        },
        _ => None,
    };
    let discriminator = match account_discriminator(data_root, config) {
        Ok(discriminator) => discriminator,
        Err(state) => return forget(cloud, state),
    };
    let key = (config.provider, discriminator);
    cached_account(cloud, key, || match google {
        Some(credentials) => google_drive_account(data_root, credentials, cloud_http_transport()),
        None => local_folder_account(&config.local_folder),
    })
}

pub(crate) fn cached_account(
    cloud: &CloudSyncState,
    key: (CloudProviderId, String),
    build: impl FnOnce() -> AccountState,
) -> AccountState {
    let mut cached = lock(&cloud.account);
    if let Some(entry) = cached.as_ref().filter(|entry| entry.key == key) {
        return AccountState::Ready(entry.account.clone());
    }
    let state = build();
    *cached = match &state {
        AccountState::Ready(account) => Some(CachedAccount {
            key,
            account: account.clone(),
        }),
        _ => None,
    };
    state
}

/// What tells two accounts of one provider apart (folder path / account id), or the
/// non-ready state.
#[cfg(any(not(target_os = "ios"), test))]
fn account_discriminator(data_root: &Path, config: &CloudConfig) -> Result<String, AccountState> {
    match config.provider {
        CloudProviderId::Off => Err(AccountState::Off),
        CloudProviderId::LocalFolder => match local_folder_account(&config.local_folder) {
            AccountState::Ready(_) => Ok(config.local_folder.clone()),
            other => Err(other),
        },
        CloudProviderId::GoogleDrive => google_account_id(data_root),
        http => Err(AccountState::Unavailable(http)),
    }
}

pub(crate) fn forget(cloud: &CloudSyncState, state: AccountState) -> AccountState {
    *lock(&cloud.account) = None;
    state
}

/// The Local folder account: folder chosen and present.
#[cfg(any(not(target_os = "ios"), test))]
fn local_folder_account(folder: &str) -> AccountState {
    if folder.trim().is_empty() {
        return AccountState::NeedsSignIn("Choose the folder to sync with.");
    }
    let folder = PathBuf::from(folder);
    if !folder.is_dir() {
        return AccountState::NeedsSignIn("The cloud folder is not reachable.");
    }
    AccountState::Ready(local_folder(&folder))
}

/// A Local folder account over `folder` (also used by tests).
#[cfg(any(not(target_os = "ios"), test))]
pub fn local_folder(folder: &Path) -> CloudAccount {
    let provider = LocalFolderProvider::new(folder);
    CloudAccount {
        label: provider.account_label(),
        account_key: account_key(
            CloudProviderId::LocalFolder.as_str(),
            &local_folder_account_id(folder),
        ),
        provider: Arc::new(provider),
    }
}

/// Readable provider name for messages.
pub fn provider_name(id: CloudProviderId) -> &'static str {
    match id {
        CloudProviderId::Off => "Off",
        CloudProviderId::GoogleDrive => "Google Drive",
        CloudProviderId::Onedrive => "OneDrive",
        CloudProviderId::Dropbox => "Dropbox",
        CloudProviderId::LocalFolder => "Local folder",
    }
}

/// Mobile storage over a document tree (Android SAF / iOS bookmark), with a private journal per stable folder identity.
#[cfg(any(mobile, test))]
pub(crate) fn document_folder_account(
    tree: Arc<dyn cloud_sync::DocumentTree>,
    identity: &str,
    root: &Path,
    scratch: &Path,
) -> Result<CloudAccount, cloud_sync::CloudError> {
    let key = account_key(CloudProviderId::LocalFolder.as_str(), identity);
    let label = tree.label();
    let provider = cloud_sync::DocumentFolderProvider::new(
        tree,
        scratch,
        root.join("cloud/saf-intents").join(&key),
        &cloud_sync::current_computer_name(),
    )?;
    Ok(CloudAccount {
        provider: Arc::new(provider),
        account_key: key,
        label,
    })
}

#[cfg(any(mobile, test))]
pub(crate) fn cached_folder(
    cloud: &CloudSyncState,
    id: &str,
    uri: &str,
    build: impl FnOnce() -> Result<CloudAccount, cloud_sync::CloudError>,
) -> AccountState {
    let key = (CloudProviderId::LocalFolder, format!("{id}\0{uri}"));
    cached_account(cloud, key, || match build() {
        Ok(a) => AccountState::Ready(a),
        Err(_) => AccountState::NeedsSignIn("Cannot prepare the sync folder. Choose it again."),
    })
}

/// An index scan can finish after another account has replaced its provider.
pub(crate) fn check_provider(
    cloud: &CloudSyncState,
    account: &CloudAccount,
    invalidate: bool,
) -> bool {
    let mut slot = lock(&cloud.account);
    if slot
        .as_ref()
        .is_some_and(|cached| Arc::ptr_eq(&cached.account.provider, &account.provider))
    {
        if invalidate {
            *slot = None;
        }
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use cloud_sync::SyncUnit;
    use system_catalog::{ANDROID_SYSTEMS, DREAMCAST, GC, NDS, NES, PS2, PSP, PSX, SNES, WII};

    #[test]
    fn mobile_scope_for_unit_table() {
        let phone = SyncScope {
            android: true,
            ..SyncScope::default()
        };
        let sha1 = "6b47bb75d16514b6a476aa0c73a683a2a4c18765";
        let scope = |system: &str| {
            let unit = SyncUnit::game(system, sha1, PathBuf::from("saves")).unwrap();
            scope_for_unit(phone, &unit)
        };
        let covers = |system: &str, file: &str| scope(system).in_scope(file, 1);
        // (system, slots of the standard core, slots of our core)
        for (system, slots, own) in [
            (SNES.id, true, true),
            (NES.id, false, true),
            (PSX.id, false, true),
            (NDS.id, false, true),
            (DREAMCAST.id, false, false),
            (PSP.id, false, false),
            (GC.id, false, false),
            (WII.id, false, false),
            (PS2.id, false, false),
        ] {
            assert_eq!(covers(system, "slot1.state"), slots, "{system}");
            assert_eq!(covers(system, "nostyra-slot1.state"), own, "{system}");
            assert_eq!(covers(system, "nostyra-slot1.json"), own, "{system}");
            assert!(!covers(system, "nostyra-auto.state"), "{system}");
            assert!(covers(system, "save.srm") && covers(system, "rtc.nostyra.bin"));
        }
        assert!(covers(PSX.id, ipc_protocol::SECOND_CARD_FILE_NAME));
        for end in ipc_protocol::CARD_FILE_ENDINGS {
            assert!(covers(DREAMCAST.id, &format!("T1401N{end}")), "{end}");
        }
        assert!(covers(PSP.id, "PSP/SAVEDATA/ULUS10041/DATA.BIN"));
        assert!(covers(GC.id, ipc_protocol::OWN_GAMECUBE_CARD_FILE_NAME));
        assert!(covers(WII.id, ipc_protocol::OWN_WII_SAVES_FILE_NAME));
        assert!(covers(PS2.id, ipc_protocol::OWN_PS2_CARD_FILE_NAME));
        // The scope has no way to see the chosen core, so with `nostyra_nes` chosen
        // `slot1.state` of a NES game stays out as above.
        for system in ANDROID_SYSTEMS {
            let syncs = scope(system.id).own_core_states;
            let has_large = [DREAMCAST, PSP, GC, WII, PS2]
                .map(|large| large.id)
                .contains(&system.id);
            assert_eq!(syncs, !has_large, "{}", system.id);
        }
        let cards = SyncUnit::ps2_memcards(Path::new("data"));
        assert!(!scope_for_unit(phone, &cards).own_core_states);
        // The core choices: the same files on phones and desktops.
        let choices = SyncUnit::core_choices(Path::new("data"));
        for device in [phone, SyncScope::default()] {
            let scope = scope_for_unit(device, &choices);
            assert!(scope.in_scope("snes.json", 30) && scope.in_scope("later.json", 30));
            assert!(!scope.in_scope("snes.json", 5000) && !scope.in_scope("save.srm", 30));
        }
        // Desktop: untouched.
        let unit = SyncUnit::game(NES.id, sha1, PathBuf::from("saves")).unwrap();
        let desktop = scope_for_unit(SyncScope::default(), &unit);
        assert_eq!(desktop, SyncScope::default());
    }
}
