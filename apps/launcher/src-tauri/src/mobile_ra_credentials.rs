//! RetroAchievements credentials stored under a device-bound key (Android Keystore / iOS Keychain).
use achievements::Credentials;
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, MutexGuard};
use tauri::{plugin::PluginHandle, AppHandle, Manager};

static CREDENTIAL_LOCK: Mutex<()> = Mutex::new(());

/// Serializes credential changes with expiry and replay for the active account.
pub fn lock_credentials() -> MutexGuard<'static, ()> {
    CREDENTIAL_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

#[derive(Serialize)]
struct Store<'a> {
    user: &'a str,
    token: &'a str,
}

#[derive(Deserialize)]
struct Stored {
    user: Option<String>,
    token: Option<String>,
}

pub fn save(app: &AppHandle, credentials: &Credentials) -> Result<(), String> {
    let plugin = app
        .try_state::<PluginHandle<tauri::Wry>>()
        .ok_or("Mobile plugin unavailable")?;
    let _: serde_json::Value = plugin
        .run_mobile_plugin(
            "saveRaCredentials",
            Store {
                user: &credentials.user,
                token: &credentials.token,
            },
        )
        .map_err(|_| "Cannot securely store RetroAchievements credentials".to_owned())?;
    Ok(())
}

pub fn load(app: &AppHandle) -> Result<Option<Credentials>, String> {
    let plugin = app
        .try_state::<PluginHandle<tauri::Wry>>()
        .ok_or("Mobile plugin unavailable")?;
    let stored: Stored = plugin
        .run_mobile_plugin("loadRaCredentials", ())
        .map_err(|_| "Cannot read RetroAchievements credentials".to_owned())?;
    Ok(match (stored.user, stored.token) {
        (Some(user), Some(token)) if !user.is_empty() && !token.is_empty() => {
            Some(Credentials { user, token })
        }
        _ => None,
    })
}

pub fn clear(app: &AppHandle) -> Result<(), String> {
    let plugin = app
        .try_state::<PluginHandle<tauri::Wry>>()
        .ok_or("Mobile plugin unavailable")?;
    let _: serde_json::Value = plugin
        .run_mobile_plugin("clearRaCredentials", ())
        .map_err(|_| "Cannot remove RetroAchievements credentials".to_owned())?;
    Ok(())
}

/// Scope snapshots, offline responses, and unlock journals to one account.
pub fn account_root(data_root: &std::path::Path, user: &str) -> std::path::PathBuf {
    use md5::{Digest, Md5};
    let hash = Md5::digest(user.to_lowercase().as_bytes());
    data_root
        .join("ra-accounts")
        .join(hash.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

#[derive(Clone)]
pub struct CacheCodec(pub AppHandle);

#[derive(Serialize, Deserialize)]
struct CacheData {
    data: String,
}

impl achievements::OfflineCacheCodec for CacheCodec {
    fn encode(&self, plaintext: &[u8]) -> std::io::Result<Vec<u8>> {
        self.transform("encryptRaCache", plaintext)
    }

    fn decode(&self, ciphertext: &[u8]) -> std::io::Result<Vec<u8>> {
        self.transform("decryptRaCache", ciphertext)
    }
}

impl CacheCodec {
    fn transform(&self, command: &str, bytes: &[u8]) -> std::io::Result<Vec<u8>> {
        let data = std::str::from_utf8(bytes).map_err(std::io::Error::other)?;
        let plugin = self
            .0
            .try_state::<PluginHandle<tauri::Wry>>()
            .ok_or_else(|| std::io::Error::other("Mobile plugin unavailable"))?;
        let result: CacheData = plugin
            .run_mobile_plugin(
                command,
                CacheData {
                    data: data.to_owned(),
                },
            )
            .map_err(|_| std::io::Error::other("Cannot protect achievement cache"))?;
        Ok(result.data.into_bytes())
    }
}
