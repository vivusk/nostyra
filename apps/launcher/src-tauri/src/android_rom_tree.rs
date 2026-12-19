//! Android Storage Access Framework entry point for library folders.

#[cfg(target_os = "android")]
use serde::Deserialize;
#[cfg(target_os = "android")]
use tauri::{plugin::PluginHandle, Manager, Runtime};

#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct TreeResponse {
    uri: Option<String>,
}

#[cfg(target_os = "android")]
pub fn init<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("rom-tree")
        .setup(|app, api| {
            let plugin = api.register_android_plugin("com.nostyra.launcher", "RomTreePlugin")?;
            app.manage(plugin);
            Ok(())
        })
        .build()
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn pick_android_rom_tree(app: tauri::AppHandle) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let plugin = app.state::<PluginHandle<tauri::Wry>>();
        let response: TreeResponse = plugin
            .run_mobile_plugin("chooseTree", ())
            .map_err(|error| error.to_string())?;
        Ok(response.uri)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn pick_android_rom_tree() -> Result<Option<String>, String> {
    Err("Android folder picker is unavailable on this platform".into())
}
