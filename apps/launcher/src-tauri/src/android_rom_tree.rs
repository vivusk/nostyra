//! Android Storage Access Framework entry point for library folders.

#[cfg(mobile)]
use serde::Deserialize;
#[cfg(mobile)]
use tauri::{plugin::PluginHandle, Manager};

#[cfg(mobile)]
#[derive(Deserialize, serde::Serialize)]
pub struct TreeResponse {
    label: Option<String>,
    uri: Option<String>,
}

#[cfg(target_os = "android")]
pub fn init<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("rom-tree")
        .setup(|app, api| {
            let plugin = api.register_android_plugin("com.nostyra.launcher", "RomTreePlugin")?;
            app.manage(plugin);
            Ok(())
        })
        .build()
}

#[cfg(mobile)]
#[tauri::command]
pub async fn pick_mobile_rom_tree(app: tauri::AppHandle) -> Result<Option<TreeResponse>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let plugin = app.state::<PluginHandle<tauri::Wry>>();
        let response: TreeResponse =
            plugin
                .run_mobile_plugin("chooseTree", ())
                .map_err(|error| {
                    tracing::warn!(%error, "ROM folder picker failed");
                    error.to_string()
                })?;
        Ok(response.uri.is_some().then_some(response))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(not(mobile))]
#[tauri::command]
pub async fn pick_mobile_rom_tree() -> Result<Option<String>, String> {
    Err("Mobile folder picker is unavailable on this platform".into())
}
