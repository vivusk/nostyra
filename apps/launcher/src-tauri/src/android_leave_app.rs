//! Back on the first page of the launcher: the app goes to the background and keeps running.

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn leave_android_app(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::{plugin::PluginHandle, Manager};

    tauri::async_runtime::spawn_blocking(move || {
        app.state::<PluginHandle<tauri::Wry>>()
            .run_mobile_plugin::<serde_json::Value>("leaveApp", ())
            .map(drop)
            .map_err(|error| {
                tracing::warn!(%error, "could not leave the app");
                error.to_string()
            })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn leave_android_app() -> Result<(), String> {
    Err("Only Android has a Back button.".into())
}
