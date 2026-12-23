//! Reuse the Swift game plugin's handle for document access.
use tauri::{plugin::PluginHandle, Manager};

pub fn init() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    ios_native_bridge::init()
}

pub fn forget(app: tauri::AppHandle, uri: String) {
    tauri::async_runtime::spawn_blocking(move || {
        let plugin = app.state::<PluginHandle<tauri::Wry>>();
        if plugin
            .run_mobile_plugin::<bool>("removeTree", serde_json::json!({ "uri": uri }))
            .is_err()
        {
            tracing::warn!("Cannot remove ROM bookmark");
        }
    });
}
