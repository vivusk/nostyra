//! iOS security-scoped bookmark adapter (`nostyra-sync://`) and background-task
//! grace period for post-session save push. Folder identity comes from a marker
//! in the selected directory and survives replacing a bookmark. Plugin calls run
//! off the main thread.

use crate::app_state::lock;
use crate::cloud_sync_state::CloudSyncState;
use crate::mobile_sync_tree_replies::*;
use cloud_sync::{CloudError, DocumentTree, ListEntry};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::Path,
    sync::{atomic::AtomicBool, Arc, Mutex, OnceLock},
    time::Instant,
};
use tauri::{plugin::PluginHandle, AppHandle, Manager, Wry};

pub(super) fn call<T: DeserializeOwned>(
    app: &AppHandle,
    name: &str,
    args: Value,
) -> Result<T, CloudError> {
    let plugin = app.try_state::<PluginHandle<Wry>>().ok_or_else(io_error)?;
    decode(
        plugin
            .run_mobile_plugin(name, args)
            .map_err(|_| io_error())?,
    )
}

pub fn persisted(app: &AppHandle) -> Result<Vec<String>, CloudError> {
    #[derive(serde::Deserialize)]
    struct Trees {
        uris: Vec<String>,
    }
    Ok(call::<Trees>(app, "persistedSyncTrees", json!({}))?.uris)
}

pub fn check(
    app: &AppHandle,
    uri: &str,
    selected_identity: Option<&str>,
) -> Result<Grant, CloudError> {
    call(
        app,
        "checkSyncTree",
        json!({ "uri": uri, "selectedIdentity": selected_identity }),
    )
}

pub fn release(app: &AppHandle, uri: &str, keep_read: bool) -> Result<(), CloudError> {
    call::<Value>(
        app,
        "releaseSyncTree",
        json!({ "uri": uri, "keepRead": keep_read }),
    )
    .map(drop)
}

pub struct IosSyncTree {
    pub app: AppHandle,
    pub uri: String,
    pub label: String,
}

impl IosSyncTree {
    fn run<T: DeserializeOwned>(
        &self,
        name: &str,
        path: &str,
        deadline: Option<Instant>,
        mut args: Value,
    ) -> Result<T, CloudError> {
        args["uri"] = json!(self.uri);
        args["path"] = json!(path);
        args["timeoutMs"] = json!(timeout_ms(deadline)?);
        call(&self.app, name, args)
    }
}

impl DocumentTree for IosSyncTree {
    fn list(&self, path: &str, deadline: Option<Instant>) -> Result<Vec<ListEntry>, CloudError> {
        let listing: Listing = self.run("syncTreeList", path, deadline, json!({}))?;
        Ok(listing.entries.into_iter().map(Into::into).collect())
    }

    fn export(
        &self,
        path: &str,
        dest: &Path,
        limit: Option<u64>,
        deadline: Option<Instant>,
    ) -> Result<u64, CloudError> {
        let size: Size = self.run(
            "syncTreeExport",
            path,
            deadline,
            json!({ "dest": dest, "limit": limit }),
        )?;
        Ok(size.size)
    }

    fn import(
        &self,
        path: &str,
        source: &Path,
        deadline: Option<Instant>,
    ) -> Result<u64, CloudError> {
        let size: Size = self.run(
            "syncTreeImport",
            path,
            deadline,
            json!({ "source": source }),
        )?;
        Ok(size.size)
    }

    fn delete(
        &self,
        path: &str,
        recursive: bool,
        deadline: Option<Instant>,
    ) -> Result<(), CloudError> {
        self.run::<Value>(
            "syncTreeDelete",
            path,
            deadline,
            json!({ "recursive": recursive }),
        )
        .map(drop)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

#[tauri::command]
pub async fn pick_mobile_sync_tree(app: tauri::AppHandle) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::mobile_local_folder_account::recover_grants(&app);
        call::<Choice>(&app, "chooseSyncTree", json!({}))
            .map(|choice| choice.uri)
            .map_err(|error| {
                tracing::warn!(target: "cloud_sync", %error, "sync folder picker failed");
                error.to_string()
            })
    })
    .await
    .map_err(|_| "Sync folder picker unavailable".to_owned())?
}

// ---------------------------------------------------------------------------
// iOS background task grace period for post-session save push
// ---------------------------------------------------------------------------

struct ActiveBackgroundWork {
    app: AppHandle,
    stop: Arc<AtomicBool>,
}

static BG_WORK: OnceLock<Mutex<HashMap<u64, ActiveBackgroundWork>>> = OnceLock::new();

fn bg_work() -> &'static Mutex<HashMap<u64, ActiveBackgroundWork>> {
    BG_WORK.get_or_init(|| Mutex::new(HashMap::new()))
}

/// RAII guard that keeps an iOS `UIBackgroundTask` alive for the duration of a
/// post-session save push and ends it cleanly on drop.
pub struct BackgroundWorkGuard {
    app: AppHandle,
    id: Option<u64>,
}

impl BackgroundWorkGuard {
    pub fn begin(app: &AppHandle, stop: Arc<AtomicBool>) -> Self {
        #[derive(serde::Deserialize)]
        struct BeginReply {
            id: Option<u64>,
        }
        let id = app
            .try_state::<PluginHandle<Wry>>()
            .and_then(|plugin| {
                plugin
                    .run_mobile_plugin::<BeginReply>("beginBackgroundWork", json!({}))
                    .ok()
            })
            .and_then(|reply| reply.id);
        if let Some(task_id) = id {
            lock(bg_work()).insert(
                task_id,
                ActiveBackgroundWork {
                    app: app.clone(),
                    stop,
                },
            );
        }
        Self {
            app: app.clone(),
            id,
        }
    }
}

impl Drop for BackgroundWorkGuard {
    fn drop(&mut self) {
        let Some(task_id) = self.id.take() else {
            return;
        };
        lock(bg_work()).remove(&task_id);
        if let Some(plugin) = self.app.try_state::<PluginHandle<Wry>>() {
            let _ =
                plugin.run_mobile_plugin::<Value>("endBackgroundWork", json!({ "id": task_id }));
        }
    }
}

/// Called from Swift's `UIApplication.beginBackgroundTask` expiration handler via C FFI.
/// Cancels the in-flight sync job cleanly so iOS does not kill the process mid-write;
/// the unsynced save is retried on the next app open.
pub fn background_work_expired(task_id: u64) {
    let entry = lock(bg_work()).remove(&task_id);
    if let Some(ActiveBackgroundWork { app, stop }) = entry {
        tracing::info!(target: "cloud_sync", task_id, "iOS background grace expired: cancelling save push");
        let state = app.state::<crate::app_state::AppState>();
        let cloud: &CloudSyncState = &state.cloud;
        cloud.stop_job_with(&stop);
    }
}
