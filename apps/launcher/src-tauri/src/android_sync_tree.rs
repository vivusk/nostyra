//! SAF adapter. All synchronous plugin calls must run off the main thread.
#[cfg(target_os = "android")]
pub use mobile::*;

#[cfg(target_os = "android")]
mod mobile {
    use crate::android_sync_tree_replies::*;
    use cloud_sync::{CloudError, DocumentTree, ListEntry};
    use serde::de::DeserializeOwned;
    use serde_json::{json, Value};
    use std::{path::Path, time::Instant};
    use tauri::{plugin::PluginHandle, AppHandle, Manager, Runtime, Wry};

    struct SyncTree<R: Runtime>(PluginHandle<R>);

    pub fn init<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
        tauri::plugin::Builder::new("sync-tree")
            .setup(|app, api| {
                let plugin =
                    api.register_android_plugin("com.nostyra.launcher", "SyncTreePlugin")?;
                app.manage(SyncTree(plugin));
                Ok(())
            })
            .build()
    }

    pub(super) fn call<T: DeserializeOwned>(
        app: &AppHandle,
        name: &str,
        args: Value,
    ) -> Result<T, CloudError> {
        let plugin = app.state::<SyncTree<Wry>>();
        decode(
            plugin
                .0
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

    pub fn check(app: &AppHandle, uri: &str) -> Result<Grant, CloudError> {
        call(app, "checkSyncTree", json!({"uri":uri}))
    }

    pub fn release(app: &AppHandle, uri: &str, keep_read: bool) -> Result<(), CloudError> {
        call::<Value>(
            app,
            "releaseSyncTree",
            json!({"uri":uri,"keepRead":keep_read}),
        )
        .map(drop)
    }

    pub struct AndroidSyncTree {
        pub app: AppHandle,
        pub uri: String,
        pub label: String,
    }

    impl AndroidSyncTree {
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

    impl DocumentTree for AndroidSyncTree {
        fn list(
            &self,
            path: &str,
            deadline: Option<Instant>,
        ) -> Result<Vec<ListEntry>, CloudError> {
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
                json!({"dest":dest,"limit":limit}),
            )?;
            Ok(size.size)
        }

        fn import(
            &self,
            path: &str,
            source: &Path,
            deadline: Option<Instant>,
        ) -> Result<u64, CloudError> {
            let size: Size =
                self.run("syncTreeImport", path, deadline, json!({"source":source}))?;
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
                json!({"recursive":recursive}),
            )
            .map(drop)
        }

        fn label(&self) -> String {
            self.label.clone()
        }
    }
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn pick_android_sync_tree(app: tauri::AppHandle) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::android_local_folder_account::recover_grants(&app);
        mobile::call::<crate::android_sync_tree_replies::Choice>(
            &app,
            "chooseSyncTree",
            serde_json::json!({}),
        )
        .map(|choice| choice.uri)
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|_| "Sync folder picker unavailable".to_owned())?
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn pick_android_sync_tree() -> Result<Option<String>, String> {
    Err("Android folder picker is unavailable on this platform".into())
}
